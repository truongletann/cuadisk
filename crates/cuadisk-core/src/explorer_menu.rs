use std::path::Path;

use crate::scanner::strip_extended_prefix;
use crate::{CoreError, CoreResult};

const MENU_LABEL: &str = "Scan with cuadisk";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplorerMenuEntry {
    pub key_path: String,
    pub command_key_path: String,
    pub label: String,
    pub icon: String,
    pub command: String,
}

fn clean_exe_path_for_registry(exe_path: &Path) -> String {
    let raw = exe_path.to_string_lossy();
    strip_extended_prefix(raw.trim()).replace('/', "\\")
}

pub fn explorer_menu_entries(exe_path: &Path) -> Vec<ExplorerMenuEntry> {
    let exe = clean_exe_path_for_registry(exe_path);
    let icon = format!("{exe},0");
    let specs = [
        (r"Software\Classes\Drive\shell\cuadisk", "%1."),
        (r"Software\Classes\Directory\shell\cuadisk", "%1"),
        (r"Software\Classes\Directory\Background\shell\cuadisk", r"%V\."),
    ];

    specs
        .into_iter()
        .map(|(key_path, arg)| ExplorerMenuEntry {
            key_path: key_path.to_owned(),
            command_key_path: format!(r"{key_path}\command"),
            label: MENU_LABEL.to_owned(),
            icon: icon.clone(),
            command: format!("\"{exe}\" \"{arg}\""),
        })
        .collect()
}

pub fn set_explorer_context_menu(enabled: bool, exe_path: &Path) -> CoreResult<()> {
    #[cfg(windows)]
    {
        win::set_explorer_context_menu(enabled, exe_path)
    }
    #[cfg(not(windows))]
    {
        let _ = (enabled, exe_path);
        Err(CoreError::Other(
            "Explorer context menu is only supported on Windows".into(),
        ))
    }
}

pub fn is_explorer_context_menu_enabled() -> bool {
    #[cfg(windows)]
    {
        win::is_explorer_context_menu_enabled()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_CREATE_SUB_KEY, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
        REG_SZ,
    };

    struct HKeyGuard(HKEY);

    impl Drop for HKeyGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = RegCloseKey(self.0);
                }
            }
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn set_sz_value(key: HKEY, name: Option<&str>, value: &str) -> CoreResult<()> {
        let name_wide = name.map(to_wide_null);
        let value_wide = to_wide_null(value);
        let bytes = unsafe {
            std::slice::from_raw_parts(
                value_wide.as_ptr().cast::<u8>(),
                value_wide.len() * std::mem::size_of::<u16>(),
            )
        };
        let status = unsafe {
            RegSetValueExW(
                key,
                name_wide
                    .as_ref()
                    .map_or(PCWSTR::null(), |w| PCWSTR(w.as_ptr())),
                None,
                REG_SZ,
                Some(bytes),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(CoreError::Other(format!(
                "RegSetValueExW failed with code {}",
                status.0
            )));
        }
        Ok(())
    }

    fn create_hkcu_key(subkey: &str) -> CoreResult<HKeyGuard> {
        let subkey_wide = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_wide.as_ptr()),
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_CREATE_SUB_KEY,
                None,
                &mut hkey,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(CoreError::Other(format!(
                "RegCreateKeyExW('{}') failed with code {}",
                subkey, status.0
            )));
        }
        Ok(HKeyGuard(hkey))
    }

    fn delete_hkcu_tree(subkey: &str) -> CoreResult<()> {
        let subkey_wide = to_wide_null(subkey);
        let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(subkey_wide.as_ptr())) };
        if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND
        {
            return Ok(());
        }
        Err(CoreError::Other(format!(
            "RegDeleteTreeW('{}') failed with code {}",
            subkey, status.0
        )))
    }

    pub fn set_explorer_context_menu(enabled: bool, exe_path: &Path) -> CoreResult<()> {
        if enabled && clean_exe_path_for_registry(exe_path).is_empty() {
            return Err(CoreError::InvalidInput(
                "executable path is empty".into(),
            ));
        }

        let entries = explorer_menu_entries(exe_path);
        if enabled {
            for entry in entries {
                let root_key = create_hkcu_key(&entry.key_path)?;
                set_sz_value(root_key.0, None, &entry.label)?;
                set_sz_value(root_key.0, Some("Icon"), &entry.icon)?;

                let cmd_key = create_hkcu_key(&entry.command_key_path)?;
                set_sz_value(cmd_key.0, None, &entry.command)?;
            }
        } else {
            for entry in entries {
                delete_hkcu_tree(&entry.key_path)?;
            }
        }
        Ok(())
    }

    pub fn is_explorer_context_menu_enabled() -> bool {
        let entries = explorer_menu_entries(Path::new("cuadisk.exe"));
        entries.iter().all(|entry| {
            let cmd_wide = to_wide_null(&entry.command_key_path);
            let mut hkey = HKEY::default();
            let status = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(cmd_wide.as_ptr()),
                    None,
                    KEY_READ,
                    &mut hkey,
                )
            };
            if status == ERROR_SUCCESS {
                let _guard = HKeyGuard(hkey);
                true
            } else {
                false
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Models Windows `CommandLineToArgvW` backslash/quote parsing rules.
    fn parse_windows_argv(cmd: &str) -> Vec<String> {
        let mut args = Vec::new();
        let chars: Vec<char> = cmd.chars().collect();
        let mut i = 0usize;
        while i < chars.len() {
            while i < chars.len() && (chars[i] == ' ' || chars[i] == '\t') {
                i += 1;
            }
            if i >= chars.len() {
                break;
            }
            let mut arg = String::new();
            let mut in_quotes = false;
            while i < chars.len() {
                let ch = chars[i];
                if ch == '\\' {
                    let mut backslashes = 0usize;
                    while i < chars.len() && chars[i] == '\\' {
                        backslashes += 1;
                        i += 1;
                    }
                    if i < chars.len() && chars[i] == '"' {
                        for _ in 0..(backslashes / 2) {
                            arg.push('\\');
                        }
                        if backslashes % 2 == 1 {
                            arg.push('"');
                        } else {
                            in_quotes = !in_quotes;
                        }
                        i += 1;
                    } else {
                        for _ in 0..backslashes {
                            arg.push('\\');
                        }
                    }
                } else if ch == '"' {
                    in_quotes = !in_quotes;
                    i += 1;
                } else if !in_quotes && (ch == ' ' || ch == '\t') {
                    break;
                } else {
                    arg.push(ch);
                    i += 1;
                }
            }
            args.push(arg);
        }
        args
    }

    #[test]
    fn explorer_menu_entries_builds_exact_hkcu_paths_and_quoted_commands() {
        let exe = Path::new(r"\\?\C:\Program Files\cuadisk\cuadisk.exe");
        let entries = explorer_menu_entries(exe);
        assert_eq!(entries.len(), 3);

        assert_eq!(entries[0].key_path, r"Software\Classes\Drive\shell\cuadisk");
        assert_eq!(
            entries[0].command_key_path,
            r"Software\Classes\Drive\shell\cuadisk\command"
        );
        assert_eq!(entries[0].label, "Scan with cuadisk");
        assert_eq!(entries[0].icon, r"C:\Program Files\cuadisk\cuadisk.exe,0");
        assert_eq!(
            entries[0].command,
            r#""C:\Program Files\cuadisk\cuadisk.exe" "%1.""#
        );

        assert_eq!(
            entries[1].key_path,
            r"Software\Classes\Directory\shell\cuadisk"
        );
        assert_eq!(
            entries[1].command_key_path,
            r"Software\Classes\Directory\shell\cuadisk\command"
        );
        assert_eq!(
            entries[1].command,
            r#""C:\Program Files\cuadisk\cuadisk.exe" "%1""#
        );

        assert_eq!(
            entries[2].key_path,
            r"Software\Classes\Directory\Background\shell\cuadisk"
        );
        assert_eq!(
            entries[2].command_key_path,
            r"Software\Classes\Directory\Background\shell\cuadisk\command"
        );
        assert_eq!(
            entries[2].command,
            r#""C:\Program Files\cuadisk\cuadisk.exe" "%V\.""#
        );

        // Verify drive roots and folders round-trip through Windows argv quoting and normalize cleanly.
        let cases = [
            (&entries[0], "%1", r"C:\", r"C:\"),
            (&entries[1], "%1", r"D:\My Projects", r"D:\My Projects"),
            (&entries[2], "%V", r"C:\", r"C:\"),
            (&entries[2], "%V", r"D:\My Projects", r"D:\My Projects"),
        ];
        for (entry, placeholder, raw_target, expected_norm) in cases {
            let expanded = entry.command.replace(placeholder, raw_target);
            let argv = parse_windows_argv(&expanded);
            assert_eq!(argv.len(), 2, "expanded={expanded}");
            assert_eq!(argv[0], r"C:\Program Files\cuadisk\cuadisk.exe");
            assert_eq!(
                crate::scanner::normalize_display_target(&argv[1]),
                expected_norm,
                "expanded={expanded}, argv1={}",
                argv[1]
            );
        }
    }
}
