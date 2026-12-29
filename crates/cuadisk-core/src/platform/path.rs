use std::path::Path;

use crate::scanner::strip_extended_prefix;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PathStyle {
    Windows,
    Posix,
}

impl PathStyle {
    #[inline]
    pub const fn current() -> Self {
        #[cfg(windows)]
        {
            Self::Windows
        }
        #[cfg(not(windows))]
        {
            Self::Posix
        }
    }

    #[inline]
    pub fn detect(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.starts_with('/') {
            return Self::Posix;
        }
        if trimmed.starts_with(r"\\") || has_windows_drive_prefix(trimmed) {
            return Self::Windows;
        }
        Self::current()
    }

    #[inline]
    pub const fn separator(self) -> char {
        match self {
            Self::Windows => '\\',
            Self::Posix => '/',
        }
    }
}

#[inline]
fn has_windows_drive_prefix(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

#[inline]
fn is_drive_root_str(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

fn normalize_posix_display(trimmed: &str) -> String {
    let mut out = String::with_capacity(trimmed.len());
    let mut prev_slash = false;
    for ch in trimmed.chars() {
        if ch == '/' {
            if !prev_slash {
                out.push('/');
                prev_slash = true;
            }
        } else {
            out.push(ch);
            prev_slash = false;
        }
    }
    loop {
        while out.len() > 1 && out.ends_with('/') {
            out.pop();
        }
        if out == "/." {
            out.truncate(1);
            break;
        }
        if out.ends_with("/.") {
            let new_len = out.len() - 2;
            out.truncate(new_len);
            continue;
        }
        break;
    }
    out
}

fn normalize_windows_display(trimmed: &str) -> String {
    let mut stripped = strip_extended_prefix(trimmed).replace('/', "\\");
    while stripped.ends_with(r"\.") {
        let new_len = stripped.len() - 2;
        stripped.truncate(new_len);
        while stripped.ends_with('\\') && !is_drive_root_str(&stripped) && stripped != r"\\" {
            stripped.pop();
        }
        if stripped.len() == 2
            && stripped.as_bytes()[0].is_ascii_alphabetic()
            && stripped.as_bytes()[1] == b':'
        {
            break;
        }
    }
    if stripped.len() == 2
        && stripped.as_bytes()[0].is_ascii_alphabetic()
        && stripped.as_bytes()[1] == b':'
    {
        return format!("{stripped}\\");
    }
    if is_drive_root_str(&stripped) {
        stripped
    } else {
        stripped.trim_end_matches('\\').to_string()
    }
}

pub fn normalize_display_target(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match PathStyle::detect(trimmed) {
        PathStyle::Posix => normalize_posix_display(trimmed),
        PathStyle::Windows => normalize_windows_display(trimmed),
    }
}

pub fn split_norm_path(norm: &str) -> (PathStyle, bool, Vec<&str>) {
    let style = PathStyle::detect(norm);
    match style {
        PathStyle::Windows => {
            let is_unc = norm.starts_with(r"\\");
            let parts = norm.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
            (PathStyle::Windows, is_unc, parts)
        }
        PathStyle::Posix => {
            let parts = norm.split('/').filter(|s| !s.is_empty()).collect();
            (PathStyle::Posix, false, parts)
        }
    }
}

pub fn normalize_cmp_key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match PathStyle::detect(trimmed) {
        PathStyle::Posix => {
            #[cfg(unix)]
            let resolved = std::path::absolute(Path::new(trimmed))
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| trimmed.to_owned());
            #[cfg(not(unix))]
            let resolved = trimmed.to_owned();
            let norm = normalize_posix_display(&resolved);
            #[cfg(target_os = "macos")]
            {
                norm.to_lowercase()
            }
            #[cfg(not(target_os = "macos"))]
            {
                norm
            }
        }
        PathStyle::Windows => {
            let stripped = strip_extended_prefix(trimmed).replace('/', "\\");
            #[cfg(windows)]
            let resolved = std::path::absolute(Path::new(&stripped))
                .map(|p| strip_extended_prefix(&p.to_string_lossy()).replace('/', "\\"))
                .unwrap_or(stripped);
            #[cfg(not(windows))]
            let resolved = stripped;
            normalize_windows_display(&resolved).to_lowercase()
        }
    }
}

fn resolve_lexical_segments<'a>(segments: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut stack = Vec::new();
    for seg in segments {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            other => stack.push(other),
        }
    }
    stack
}

fn is_windows_volume_guid_segment(seg: &str) -> bool {
    let Some(rest) = seg
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("Volume{"))
        .and_then(|_| seg.get(7..))
    else {
        return false;
    };
    rest.ends_with('}') && rest.len() > 1 && !rest[..rest.len() - 1].contains(['\\', '}'])
}

pub fn is_root_shape(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    match PathStyle::detect(trimmed) {
        PathStyle::Posix => {
            if !trimmed.starts_with('/') {
                return false;
            }
            let parts = resolve_lexical_segments(trimmed.split('/'));
            if parts.is_empty() {
                return true;
            }
            parts.len() == 2 && parts[0].eq_ignore_ascii_case("volumes")
        }
        PathStyle::Windows => {
            let slash_norm = trimmed.replace('/', "\\");
            let had_ext_prefix = slash_norm.starts_with(r"\\?\");
            let stripped = strip_extended_prefix(trimmed).replace('/', "\\");
            let no_trail = stripped.trim_end_matches('\\');
            if no_trail.is_empty() {
                return true;
            }
            if had_ext_prefix {
                let mut split = no_trail.split('\\');
                if let Some(first) = split.next() {
                    if is_windows_volume_guid_segment(first) {
                        let rest = resolve_lexical_segments(split);
                        return rest.is_empty();
                    }
                }
            }
            let bytes = no_trail.as_bytes();
            if has_windows_drive_prefix(no_trail) {
                if bytes.len() == 2 {
                    return true;
                }
                if bytes[2] == b'\\' {
                    let rest = resolve_lexical_segments(no_trail[3..].split('\\'));
                    return rest.is_empty();
                }
                return false;
            }
            if let Some(unc) = no_trail.strip_prefix("\\\\") {
                let mut raw_parts = unc.split('\\').filter(|s| !s.is_empty());
                let Some(_server) = raw_parts.next() else {
                    return true;
                };
                let Some(_share) = raw_parts.next() else {
                    return true;
                };
                let rest = resolve_lexical_segments(raw_parts);
                return rest.is_empty();
            }
            false
        }
    }
}

pub fn is_protected_posix_root(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || PathStyle::detect(trimmed) != PathStyle::Posix || !trimmed.starts_with('/') {
        return false;
    }
    let parts = resolve_lexical_segments(trimmed.split('/'));
    if parts.is_empty() {
        return true;
    }
    if parts.len() == 1 {
        return matches!(
            parts[0].to_ascii_lowercase().as_str(),
            "system"
                | "usr"
                | "bin"
                | "sbin"
                | "users"
                | "applications"
                | "library"
                | "private"
                | "volumes"
        );
    }
    parts.len() == 2 && parts[0].eq_ignore_ascii_case("volumes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_style_detects_posix_and_windows_paths() {
        assert_eq!(PathStyle::detect("/"), PathStyle::Posix);
        assert_eq!(PathStyle::detect("/Users/alice"), PathStyle::Posix);
        assert_eq!(PathStyle::detect("//Users//alice"), PathStyle::Posix);
        assert_eq!(PathStyle::detect(r"C:\Users\alice"), PathStyle::Windows);
        assert_eq!(PathStyle::detect("d:/projects"), PathStyle::Windows);
        assert_eq!(PathStyle::detect("E:"), PathStyle::Windows);
        assert_eq!(PathStyle::detect(r"\\server\share"), PathStyle::Windows);
        assert_eq!(PathStyle::detect(r"\\?\C:\foo"), PathStyle::Windows);
        assert_eq!(PathStyle::detect("relative/path"), PathStyle::current());
        assert_eq!(PathStyle::Posix.separator(), '/');
        assert_eq!(PathStyle::Windows.separator(), '\\');
    }

    #[test]
    fn normalize_display_target_handles_posix_and_windows_paths() {
        assert_eq!(normalize_display_target("/"), "/");
        assert_eq!(normalize_display_target("///"), "/");
        assert_eq!(normalize_display_target("/."), "/");
        assert_eq!(normalize_display_target("/./."), "/");
        assert_eq!(normalize_display_target("/Users/alice/"), "/Users/alice");
        assert_eq!(normalize_display_target("/Users/alice/."), "/Users/alice");
        assert_eq!(normalize_display_target("/Users/alice/./"), "/Users/alice");
        assert_eq!(normalize_display_target("//Users//alice"), "/Users/alice");
        assert_eq!(normalize_display_target("/Users/alice/.."), "/Users/alice/..");
        assert_eq!(normalize_display_target("  /Users/alice/  "), "/Users/alice");

        assert_eq!(normalize_display_target(r"C:\Users\alice\"), r"C:\Users\alice");
        assert_eq!(normalize_display_target(r"C:\."), r"C:\");
        assert_eq!(normalize_display_target(r"C:\\."), r"C:\");
        assert_eq!(normalize_display_target("C:"), r"C:\");
        assert_eq!(normalize_display_target("d:/"), r"d:\");
        assert_eq!(normalize_display_target(r"D:\My Projects\."), r"D:\My Projects");
        assert_eq!(normalize_display_target(r"\\?\unc\server\share\."), r"\\server\share");
        assert_eq!(normalize_display_target(r"C:\dir\.."), r"C:\dir\..");
        assert_eq!(normalize_display_target("   "), "");
    }

    #[test]
    fn is_root_shape_handles_posix_macos_volumes_and_windows_roots() {
        assert!(is_root_shape("/"));
        assert!(is_root_shape("///"));
        assert!(is_root_shape("/."));
        assert!(is_root_shape("/foo/.."));
        assert!(is_root_shape("/Volumes/MySSD"));
        assert!(is_root_shape("/Volumes/MySSD/"));
        assert!(is_root_shape("/Volumes/MySSD/sub/.."));
        assert!(!is_root_shape("/Volumes/MySSD/sub"));
        assert!(!is_root_shape("/Users/alice"));

        assert!(is_root_shape(r"C:\"));
        assert!(is_root_shape(r"C:\."));
        assert!(is_root_shape(r"C:\foo\.."));
        assert!(is_root_shape("d:/"));
        assert!(is_root_shape("E:"));
        assert!(is_root_shape(r"\\?\C:\"));
        assert!(is_root_shape(r"\\server\share"));
        assert!(is_root_shape(r"\\server\share\"));
        assert!(is_root_shape(r"\\server\share\sub\.."));
        assert!(is_root_shape(r"\\?\unc\server\share"));
        assert!(is_root_shape(r"\\?\unc\server\share\"));
        assert!(is_root_shape(
            r"\\?\Volume{12345678-1234-1234-1234-123456789abc}\"
        ));
        assert!(is_root_shape(
            r"\\?\volume{12345678-1234-1234-1234-123456789abc}\"
        ));
        assert!(!is_root_shape(r"C:\Users\Travis"));
        assert!(!is_root_shape(r"\\server\share\folder"));
        assert!(!is_root_shape(r"\\?\unc\server\share\sub"));
        assert!(!is_root_shape(
            r"\\?\Volume{12345678-1234-1234-1234-123456789abc}\Users"
        ));
        assert!(!is_root_shape(
            r"Volume{12345678-1234-1234-1234-123456789abc}"
        ));
        assert!(!is_root_shape(""));
    }

    #[test]
    fn is_protected_posix_root_blocks_system_and_volume_mount_roots() {
        for blocked in [
            "/",
            "///",
            "/.",
            "/foo/..",
            "/System",
            "/System/",
            "/system",
            "/usr",
            "/bin",
            "/sbin",
            "/Users",
            "/Users/",
            "/Users/alice/..",
            "/Applications",
            "/Library",
            "/private",
            "/Volumes",
            "/Volumes/",
            "/Volumes/MySSD",
            "/Volumes/Macintosh HD/",
            "/Volumes/MySSD/sub/..",
        ] {
            assert!(is_protected_posix_root(blocked), "expected {blocked} to be protected");
        }

        for allowed in [
            "/Users/alice",
            "/Users/alice/Downloads",
            "/Volumes/MySSD/Projects",
            "/Applications/App.app",
            "/Library/Caches/foo",
            "/private/tmp/work",
            "/tmp/test",
            r"C:\Users",
            "",
        ] {
            assert!(!is_protected_posix_root(allowed), "expected {allowed} to be allowed");
        }
    }

    #[test]
    fn split_norm_path_handles_posix_windows_and_unc() {
        assert_eq!(split_norm_path("/"), (PathStyle::Posix, false, Vec::<&str>::new()));
        assert_eq!(
            split_norm_path("/Users/alice"),
            (PathStyle::Posix, false, vec!["Users", "alice"])
        );
        assert_eq!(
            split_norm_path(r"C:\Users\alice"),
            (PathStyle::Windows, false, vec!["C:", "Users", "alice"])
        );
        assert_eq!(
            split_norm_path(r"\\server\share\dir"),
            (PathStyle::Windows, true, vec!["server", "share", "dir"])
        );
    }

    #[test]
    fn normalize_cmp_key_preserves_posix_slashes_and_normalizes_windows() {
        assert_eq!(normalize_cmp_key("/"), "/");
        let posix_key = normalize_cmp_key("/Users/alice/");
        assert!(posix_key.starts_with('/'));
        assert!(!posix_key.contains('\\'));
        assert!(posix_key.eq_ignore_ascii_case("/Users/alice"));

        assert_eq!(normalize_cmp_key(r"C:\Users\Alice\"), r"c:\users\alice");
        assert_eq!(normalize_cmp_key(r"C:\"), r"c:\");
        assert_eq!(
            normalize_cmp_key(r"\\?\UNC\Server\Share\Dir\"),
            r"\\server\share\dir"
        );
    }
}
