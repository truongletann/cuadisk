pub mod access;
pub mod bloat;
pub mod dedup;
pub mod drives;
pub mod file_ops;
pub mod scanner;
pub mod settings;

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};

    use super::access::{disk_access_status_from_probe, FDA_SETTINGS_URL};
    use super::file_ops::{
        build_get_info_osascript_args, build_open_terminal_args, build_reveal_in_finder_args,
        build_ssh_terminal_osascript_args,
    };
    use super::settings::resolve_macos_settings_path;
    use crate::ElevationModel;

    #[test]
    fn macos_launchers_pass_special_character_paths_via_argv_without_injection() {
        let tricky = "/Users/Tiến/My 'Docs' \"2026\" (1)\\test.txt";

        let finder_args = build_reveal_in_finder_args(tricky);
        assert_eq!(finder_args, vec!["-R", tricky]);

        let terminal_args = build_open_terminal_args(Path::new(tricky));
        assert_eq!(terminal_args, vec!["-a", "Terminal", tricky]);

        let get_info_args = build_get_info_osascript_args(tricky);
        assert_eq!(get_info_args[0], "-e");
        let script = &get_info_args[1];
        assert!(script.contains("on run argv"), "script must use on run argv: {script}");
        assert!(
            script.contains("POSIX file (item 1 of argv) as alias"),
            "script must convert argv item 1 via POSIX file: {script}"
        );
        assert!(
            !script.contains(tricky) && !script.contains("Tiến") && !script.contains("Docs"),
            "path must NEVER be interpolated into AppleScript code: {script}"
        );
        assert_eq!(
            get_info_args.last().map(String::as_str),
            Some(tricky),
            "raw path must be passed as its own verbatim argv entry"
        );

        let ssh_args = vec![
            "-t".to_owned(),
            "-i".to_owned(),
            tricky.to_owned(),
            "deploy@example.com".to_owned(),
            format!("cd '{}' && exec \"${{SHELL:-/bin/sh}}\" -l", "/var/log/my 'app'"),
        ];
        let ssh_osascript_args = build_ssh_terminal_osascript_args(&ssh_args);
        assert_eq!(ssh_osascript_args[0], "-e");
        let ssh_script = &ssh_osascript_args[1];
        assert!(
            ssh_script.contains("on run argv"),
            "SSH script must use on run argv: {ssh_script}"
        );
        assert!(
            ssh_script.contains("do script (item 1 of argv)"),
            "SSH script must pass argv item 1 to do script: {ssh_script}"
        );
        assert!(
            !ssh_script.contains("Tiến")
                && !ssh_script.contains("deploy@example.com")
                && !ssh_script.contains("Docs"),
            "SSH args must NEVER be interpolated into AppleScript code: {ssh_script}"
        );
        let cmd_arg = ssh_osascript_args.last().expect("missing argv command");
        assert!(cmd_arg.starts_with("ssh "));
        assert!(
            cmd_arg.contains("'/Users/Tiến/My '\\''Docs'\\'' \"2026\" (1)\\test.txt'"),
            "SSH command arg must safely POSIX-single-quote special chars: {cmd_arg}"
        );
    }

    #[test]
    fn macos_settings_path_uses_application_support_never_bundle_dir() {
        assert_eq!(
            resolve_macos_settings_path(Some(OsStr::new("/Users/alice"))),
            PathBuf::from("/Users/alice/Library/Application Support/cuadisk/settings.json")
        );
        let fallback = resolve_macos_settings_path(None);
        assert!(fallback.ends_with(Path::new("cuadisk").join("settings.json")));
        assert!(!fallback.to_string_lossy().contains(".app"));
    }

    #[test]
    fn macos_fda_status_and_settings_url_match_contract() {
        let denied = disk_access_status_from_probe(false);
        assert!(!denied.granted);
        assert_eq!(denied.model, ElevationModel::FullDiskAccess);
        assert!(denied.can_open_settings);
        assert!(denied.detail.is_some());

        let granted = disk_access_status_from_probe(true);
        assert!(granted.granted);
        assert_eq!(granted.model, ElevationModel::FullDiskAccess);
        assert!(granted.can_open_settings);
        assert!(granted.detail.is_none());

        assert_eq!(
            FDA_SETTINGS_URL,
            "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"
        );
    }
}

