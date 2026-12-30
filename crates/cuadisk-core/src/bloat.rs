use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[cfg(windows)]
use crate::scanner::to_extended_path;
use crate::scanner::normalize_display_target;
use crate::store::{NodeFlags, NodeId, ScanMode, ScanStore};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum BloatAction {
    OpenPath(String),
    LaunchTool(String),
    CopyCommand(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BloatItemDto {
    pub id: String,
    pub title: String,
    pub path: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_label: Option<String>,
    pub explanation_key: String,
    pub safe_action: BloatAction,
}

#[derive(Debug, Clone, Default)]
pub struct BloatRoots {
    pub hiberfil: PathBuf,
    pub pagefile: PathBuf,
    pub swapfile: PathBuf,
    pub recycle_bin: PathBuf,
    pub user_temp: Option<PathBuf>,
    pub windows_temp: PathBuf,
    pub windows_update: PathBuf,
    pub winsxs: PathBuf,
    pub wsl_packages_dir: Option<PathBuf>,
    pub docker_wsl_dir: Option<PathBuf>,
}

impl BloatRoots {
    pub fn default_for_store(store: Option<&ScanStore>) -> Self {
        let system_drive = resolve_system_drive();
        let windows_dir = resolve_windows_dir(&system_drive);
        let recycle_bin = resolve_recycle_bin_root(store, &system_drive);

        let user_temp = std::env::var_os("TEMP")
            .or_else(|| std::env::var_os("TMP"))
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);

        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);

        Self {
            hiberfil: system_drive.join("hiberfil.sys"),
            pagefile: system_drive.join("pagefile.sys"),
            swapfile: system_drive.join("swapfile.sys"),
            recycle_bin,
            user_temp,
            windows_temp: windows_dir.join("Temp"),
            windows_update: windows_dir.join("SoftwareDistribution").join("Download"),
            winsxs: windows_dir.join("WinSxS"),
            wsl_packages_dir: local_app_data.as_ref().map(|p| p.join("Packages")),
            docker_wsl_dir: local_app_data.as_ref().map(|p| p.join("Docker").join("wsl")),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct StoreBloatCache {
    pub roots: BloatRoots,
    pub sizes: HashMap<String, u64>,
    pub wsl_vhdx_entries: Vec<(String, u64)>,
    pub wsl_packages_in_store: bool,
    pub docker_wsl_in_store: bool,
}

/// Captures matching bloat path sizes from an in-memory `ScanStore` so the caller
/// can drop any read lock before running fallback disk lookups.
pub fn snapshot_bloat_from_store(store: &ScanStore) -> StoreBloatCache {
    let roots = BloatRoots::default_for_store(Some(store));
    snapshot_bloat_from_store_with_roots(store, &roots)
}

pub fn snapshot_bloat_from_store_with_roots(
    store: &ScanStore,
    roots: &BloatRoots,
) -> StoreBloatCache {
    let mut cache = StoreBloatCache {
        roots: roots.clone(),
        ..Default::default()
    };

    let fixed_paths: Vec<&Path> = [
        Some(roots.hiberfil.as_path()),
        Some(roots.pagefile.as_path()),
        Some(roots.swapfile.as_path()),
        Some(roots.recycle_bin.as_path()),
        roots.user_temp.as_deref(),
        Some(roots.windows_temp.as_path()),
        Some(roots.windows_update.as_path()),
        Some(roots.winsxs.as_path()),
    ]
    .into_iter()
    .flatten()
    .collect();

    for path in fixed_paths {
        let raw = path.to_string_lossy();
        let norm_display = normalize_display_target(&raw);
        if norm_display.is_empty() {
            continue;
        }
        if let Some(node_id) = find_node_by_path(store, &norm_display) {
            cache
                .sizes
                .insert(normalize_path_key(&norm_display), store.node(node_id).logical_size);
        }
    }

    if let Some(ref pkg_dir) = roots.wsl_packages_dir {
        let norm_display = normalize_display_target(&pkg_dir.to_string_lossy());
        if !norm_display.is_empty()
            && let Some(pkg_dir_id) = find_node_by_path(store, &norm_display)
            && store.node(pkg_dir_id).is_dir()
        {
            cache.wsl_packages_in_store = true;
            collect_canonical_vhdx_from_store(store, pkg_dir_id, &mut cache.wsl_vhdx_entries);
        }
    }

    if let Some(ref docker_dir) = roots.docker_wsl_dir {
        let norm_display = normalize_display_target(&docker_dir.to_string_lossy());
        if !norm_display.is_empty()
            && let Some(docker_dir_id) = find_node_by_path(store, &norm_display)
            && store.node(docker_dir_id).is_dir()
        {
            cache.docker_wsl_in_store = true;
            collect_docker_vhdx_from_store(store, docker_dir_id, &mut cache.wsl_vhdx_entries);
        }
    }

    cache
}

pub fn inspect_bloat_from_cache(cache: &StoreBloatCache) -> Vec<BloatItemDto> {
    inspect_bloat_with_cache(&cache.roots, Some(cache))
}

pub fn inspect_bloat_layout(roots: &BloatRoots, store: Option<&ScanStore>) -> Vec<BloatItemDto> {
    let cache = store.map(|s| snapshot_bloat_from_store_with_roots(s, roots));
    inspect_bloat_with_cache(roots, cache.as_ref())
}

pub fn inspect_windows_bloat(store: Option<&ScanStore>) -> Vec<BloatItemDto> {
    let roots = BloatRoots::default_for_store(store);
    inspect_bloat_layout(&roots, store)
}

#[derive(Debug, Clone)]
pub enum SystemBloatCache {
    Windows(StoreBloatCache),
    Macos(crate::platform::macos::bloat::MacosStoreBloatCache),
    Unsupported,
}

/// Captures matching platform system bloat sizes from an in-memory `ScanStore` so
/// callers can release read locks before running disk fallbacks or CLI probes.
pub fn snapshot_system_bloat_from_store(store: &ScanStore) -> SystemBloatCache {
    #[cfg(windows)]
    {
        SystemBloatCache::Windows(snapshot_bloat_from_store(store))
    }
    #[cfg(target_os = "macos")]
    {
        SystemBloatCache::Macos(
            crate::platform::macos::bloat::snapshot_macos_bloat_from_store(store),
        )
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = store;
        SystemBloatCache::Unsupported
    }
}

pub fn inspect_system_bloat_from_cache(cache: &SystemBloatCache) -> Vec<BloatItemDto> {
    match cache {
        SystemBloatCache::Windows(win) => inspect_bloat_from_cache(win),
        SystemBloatCache::Macos(mac) => {
            crate::platform::macos::bloat::inspect_macos_bloat_from_cache(mac)
        }
        SystemBloatCache::Unsupported => Vec::new(),
    }
}

pub fn inspect_system_bloat(store: Option<&ScanStore>) -> Vec<BloatItemDto> {
    #[cfg(windows)]
    {
        inspect_windows_bloat(store)
    }
    #[cfg(target_os = "macos")]
    {
        crate::platform::macos::bloat::inspect_macos_bloat(store)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = store;
        Vec::new()
    }
}

fn inspect_bloat_with_cache(
    roots: &BloatRoots,
    cache: Option<&StoreBloatCache>,
) -> Vec<BloatItemDto> {
    let mut items = Vec::with_capacity(9);

    push_if_nonzero(
        &mut items,
        "hiberfil",
        "Hibernation File (hiberfil.sys)",
        &roots.hiberfil,
        lookup_file_size(&roots.hiberfil, cache),
        "bloat.explain.hiberfil",
        BloatAction::CopyCommand("powercfg /h off".into()),
    );

    push_if_nonzero(
        &mut items,
        "pagefile",
        "Page File (pagefile.sys)",
        &roots.pagefile,
        lookup_file_size(&roots.pagefile, cache),
        "bloat.explain.pagefile",
        BloatAction::LaunchTool("sysdm.cpl".into()),
    );

    push_if_nonzero(
        &mut items,
        "swapfile",
        "Swap File (swapfile.sys)",
        &roots.swapfile,
        lookup_file_size(&roots.swapfile, cache),
        "bloat.explain.swapfile",
        BloatAction::LaunchTool("ms-settings:storagesense".into()),
    );

    push_if_nonzero(
        &mut items,
        "recycle_bin",
        "Recycle Bin ($Recycle.Bin)",
        &roots.recycle_bin,
        lookup_dir_size(&roots.recycle_bin, cache),
        "bloat.explain.recycleBin",
        BloatAction::LaunchTool("cleanmgr.exe".into()),
    );

    if let Some(ref user_temp) = roots.user_temp {
        let display = display_path(user_temp);
        push_if_nonzero(
            &mut items,
            "user_temp",
            "User Temp (%TEMP%)",
            user_temp,
            lookup_dir_size(user_temp, cache),
            "bloat.explain.userTemp",
            BloatAction::OpenPath(display),
        );
    }

    push_if_nonzero(
        &mut items,
        "windows_temp",
        "Windows Temp",
        &roots.windows_temp,
        lookup_dir_size(&roots.windows_temp, cache),
        "bloat.explain.windowsTemp",
        BloatAction::OpenPath(display_path(&roots.windows_temp)),
    );

    push_if_nonzero(
        &mut items,
        "windows_update",
        "Windows Update Cache",
        &roots.windows_update,
        lookup_dir_size(&roots.windows_update, cache),
        "bloat.explain.windowsUpdate",
        BloatAction::LaunchTool("cleanmgr.exe".into()),
    );

    push_if_nonzero(
        &mut items,
        "winsxs",
        "WinSxS Component Store",
        &roots.winsxs,
        lookup_dir_size(&roots.winsxs, cache),
        "bloat.explain.winsxs",
        BloatAction::CopyCommand("dism /online /cleanup-image /startcomponentcleanup".into()),
    );

    if let Some(wsl_item) = inspect_wsl_vhdx(roots, cache) {
        items.push(wsl_item);
    }

    items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.id.cmp(&b.id)));
    items
}

fn push_if_nonzero(
    out: &mut Vec<BloatItemDto>,
    id: &str,
    title: &str,
    path: &Path,
    bytes: u64,
    explanation_key: &str,
    safe_action: BloatAction,
) {
    if bytes == 0 {
        return;
    }
    out.push(BloatItemDto {
        id: id.to_string(),
        title: title.to_string(),
        path: display_path(path),
        bytes,
        size_label: None,
        explanation_key: explanation_key.to_string(),
        safe_action,
    });
}

fn inspect_wsl_vhdx(roots: &BloatRoots, cache: Option<&StoreBloatCache>) -> Option<BloatItemDto> {
    let mut entries: Vec<(String, u64)> = Vec::new();
    let wsl_in_store = cache.is_some_and(|c| c.wsl_packages_in_store);
    let docker_in_store = cache.is_some_and(|c| c.docker_wsl_in_store);

    if let Some(c) = cache {
        entries.extend(c.wsl_vhdx_entries.iter().cloned());
    }
    if !wsl_in_store && let Some(ref pkg_dir) = roots.wsl_packages_dir {
        collect_canonical_vhdx_on_disk(pkg_dir, &mut entries);
    }
    if !docker_in_store && let Some(ref docker_dir) = roots.docker_wsl_dir {
        collect_docker_vhdx_on_disk(docker_dir, &mut entries);
    }

    let total_bytes: u64 = entries
        .iter()
        .fold(0u64, |acc, (_, sz)| acc.saturating_add(*sz));
    if total_bytes == 0 {
        return None;
    }

    let primary_path = entries
        .into_iter()
        .max_by(|(p1, s1), (p2, s2)| s1.cmp(s2).then_with(|| p2.cmp(p1)))
        .map(|(p, _)| p)
        .unwrap_or_default();

    Some(BloatItemDto {
        id: "wsl_vhdx".to_string(),
        title: "WSL2 / Docker Virtual Disks (.vhdx)".to_string(),
        path: primary_path,
        bytes: total_bytes,
        size_label: None,
        explanation_key: "bloat.explain.wslVhdx".to_string(),
        safe_action: BloatAction::CopyCommand("wsl --shutdown".into()),
    })
}

fn resolve_system_drive() -> PathBuf {
    let raw = std::env::var_os("SystemDrive")
        .and_then(|v| {
            let s = v.to_string_lossy().trim().to_string();
            if s.is_empty() { None } else { Some(s) }
        })
        .unwrap_or_else(|| "C:".to_string());
    let norm = normalize_display_target(&raw);
    if norm.is_empty() {
        PathBuf::from(r"C:\")
    } else {
        PathBuf::from(norm)
    }
}

fn resolve_windows_dir(system_drive: &Path) -> PathBuf {
    std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| system_drive.join("Windows"))
}

fn resolve_recycle_bin_root(store: Option<&ScanStore>, system_drive: &Path) -> PathBuf {
    let sys_norm = normalize_display_target(&system_drive.to_string_lossy());
    if let Some(s) = store {
        if s.scan_mode() == ScanMode::Combined {
            let mut first_drive: Option<String> = None;
            for child in s.children_of(s.root_id()) {
                if !s.node(child).is_dir() {
                    continue;
                }
                if let Some(drive) = extract_drive_root(s.name(child)) {
                    if eq_case_insensitive(&drive, &sys_norm) {
                        return PathBuf::from(&drive).join("$Recycle.Bin");
                    }
                    if first_drive.is_none() {
                        first_drive = Some(drive);
                    }
                }
            }
            if let Some(drive) = first_drive {
                return PathBuf::from(drive).join("$Recycle.Bin");
            }
        } else if let Some(drive) = extract_drive_root(s.root_path()) {
            return PathBuf::from(drive).join("$Recycle.Bin");
        }
    }
    system_drive.join("$Recycle.Bin")
}

fn extract_drive_root(raw: &str) -> Option<String> {
    let norm = normalize_display_target(raw);
    let bytes = norm.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some(format!("{}:\\", (bytes[0] as char).to_ascii_uppercase()))
    } else {
        None
    }
}

fn display_path(path: &Path) -> String {
    let norm = normalize_display_target(&path.to_string_lossy());
    if norm.is_empty() {
        path.to_string_lossy().into_owned()
    } else {
        norm
    }
}

fn normalize_path_key(raw: &str) -> String {
    normalize_display_target(raw).to_lowercase()
}

fn find_node_by_path(store: &ScanStore, target_norm: &str) -> Option<NodeId> {
    if store.is_empty() || store.node(store.root_id()).is_tombstoned() {
        return None;
    }

    if store.scan_mode() == ScanMode::Combined {
        for top_id in store.children_of(store.root_id()) {
            let top_node = store.node(top_id);
            if top_node.is_tombstoned() {
                continue;
            }
            let top_norm = normalize_display_target(store.name(top_id));
            if let Some(found) = walk_store_subpath(store, top_id, &top_norm, target_norm) {
                return Some(found);
            }
        }
        None
    } else {
        let root_norm = normalize_display_target(store.root_path());
        walk_store_subpath(store, store.root_id(), &root_norm, target_norm)
    }
}

fn walk_store_subpath(
    store: &ScanStore,
    base_id: NodeId,
    base_norm: &str,
    target_norm: &str,
) -> Option<NodeId> {
    let (base_unc, base_parts) = split_norm_path(base_norm);
    let (target_unc, target_parts) = split_norm_path(target_norm);
    if base_unc != target_unc || base_parts.is_empty() || target_parts.len() < base_parts.len() {
        return None;
    }
    for (a, b) in base_parts.iter().zip(target_parts.iter()) {
        if !eq_case_insensitive(a, b) {
            return None;
        }
    }

    let mut cur = base_id;
    let remaining = &target_parts[base_parts.len()..];
    for (idx, seg) in remaining.iter().enumerate() {
        let is_last = idx + 1 == remaining.len();
        let mut next = None;
        for child in store.children_of(cur) {
            let node = store.node(child);
            if node.is_tombstoned() {
                continue;
            }
            if (!is_last && !node.is_dir()) || !eq_case_insensitive(store.name(child), seg) {
                continue;
            }
            next = Some(child);
            break;
        }
        cur = next?;
    }
    if store.node(cur).is_tombstoned() {
        None
    } else {
        Some(cur)
    }
}

#[inline]
fn split_norm_path(norm: &str) -> (bool, Vec<&str>) {
    let is_unc = norm.starts_with(r"\\");
    let parts = norm.split('\\').filter(|s| !s.is_empty()).collect();
    (is_unc, parts)
}

#[inline]
fn eq_case_insensitive(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(b)
    } else {
        a.to_lowercase() == b.to_lowercase()
    }
}

#[inline]
fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle.is_ascii() {
        haystack
            .as_bytes()
            .windows(needle.len())
            .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
    } else {
        haystack.to_lowercase().contains(&needle.to_lowercase())
    }
}

#[inline]
fn ends_with_vhdx(name: &str) -> bool {
    name.len() >= 5 && name.as_bytes()[name.len() - 5..].eq_ignore_ascii_case(b".vhdx")
}

fn collect_canonical_vhdx_from_store(
    store: &ScanStore,
    pkg_dir_id: NodeId,
    out: &mut Vec<(String, u64)>,
) {
    for pkg_child in store.children_of(pkg_dir_id) {
        let pkg_node = store.node(pkg_child);
        if pkg_node.is_tombstoned()
            || !pkg_node.is_dir()
            || !contains_ascii_case_insensitive(store.name(pkg_child), "canonical")
        {
            continue;
        }
        for state_child in store.children_of(pkg_child) {
            let state_node = store.node(state_child);
            if state_node.is_tombstoned()
                || !state_node.is_dir()
                || !eq_case_insensitive(store.name(state_child), "LocalState")
            {
                continue;
            }
            for file_child in store.children_of(state_child) {
                let file_node = store.node(file_child);
                if file_node.is_tombstoned()
                    || file_node.is_dir()
                    || !eq_case_insensitive(store.name(file_child), "ext4.vhdx")
                {
                    continue;
                }
                if file_node.logical_size > 0 {
                    out.push((store.node_path(file_child), file_node.logical_size));
                }
            }
        }
    }
}

fn collect_docker_vhdx_from_store(
    store: &ScanStore,
    docker_dir_id: NodeId,
    out: &mut Vec<(String, u64)>,
) {
    let mut stack = vec![docker_dir_id];
    while let Some(dir_id) = stack.pop() {
        for child in store.children_of(dir_id) {
            let node = store.node(child);
            if node.is_tombstoned() {
                continue;
            }
            if node.is_dir() {
                if !node.flags.intersects(NodeFlags::REPARSE | NodeFlags::SYMLINK) {
                    stack.push(child);
                }
            } else if ends_with_vhdx(store.name(child)) && node.logical_size > 0 {
                out.push((store.node_path(child), node.logical_size));
            }
        }
    }
}

fn lookup_file_size(path: &Path, cache: Option<&StoreBloatCache>) -> u64 {
    if let Some(c) = cache {
        let key = normalize_path_key(&path.to_string_lossy());
        if let Some(&bytes) = c.sizes.get(&key) {
            return bytes;
        }
    }
    file_size_on_disk(path)
}

fn lookup_dir_size(path: &Path, cache: Option<&StoreBloatCache>) -> u64 {
    if let Some(c) = cache {
        let key = normalize_path_key(&path.to_string_lossy());
        if let Some(&bytes) = c.sizes.get(&key) {
            return bytes;
        }
    }
    dir_size_on_disk(path)
}

fn collect_canonical_vhdx_on_disk(pkg_dir: &Path, out: &mut Vec<(String, u64)>) {
    let Ok(entries) = std::fs::read_dir(pkg_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !contains_ascii_case_insensitive(&name_str, "canonical") {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_dir() || ft.is_symlink() {
            continue;
        }
        let vhdx = entry.path().join("LocalState").join("ext4.vhdx");
        let sz = file_size_on_disk(&vhdx);
        if sz > 0 {
            out.push((display_path(&vhdx), sz));
        }
    }
}

fn collect_docker_vhdx_on_disk(docker_dir: &Path, out: &mut Vec<(String, u64)>) {
    let mut stack = vec![docker_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            if ft.is_dir() {
                stack.push(path);
            } else if ft.is_file() {
                let name = entry.file_name();
                if ends_with_vhdx(&name.to_string_lossy()) {
                    let sz = file_size_on_disk(&path);
                    if sz > 0 {
                        out.push((display_path(&path), sz));
                    }
                }
            }
        }
    }
}

#[cfg(windows)]
fn file_size_on_disk(path: &Path) -> u64 {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        GetFileAttributesExW, GetFileExInfoStandard, FILE_ATTRIBUTE_DIRECTORY,
        FILE_ATTRIBUTE_REPARSE_POINT, WIN32_FILE_ATTRIBUTE_DATA,
    };

    let ext = to_extended_path(path);
    let wide: Vec<u16> = ext
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut data = WIN32_FILE_ATTRIBUTE_DATA::default();
    let ok = unsafe {
        GetFileAttributesExW(
            PCWSTR(wide.as_ptr()),
            GetFileExInfoStandard,
            (&mut data as *mut WIN32_FILE_ATTRIBUTE_DATA).cast(),
        )
    };
    if ok.is_err() {
        return 0;
    }
    if (data.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY.0 | FILE_ATTRIBUTE_REPARSE_POINT.0)) != 0
    {
        return 0;
    }
    (u64::from(data.nFileSizeHigh) << 32) | u64::from(data.nFileSizeLow)
}

#[cfg(not(windows))]
fn file_size_on_disk(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() || meta.is_dir() {
        return 0;
    }
    meta.len()
}

#[cfg(windows)]
fn dir_size_on_disk(dir: &Path) -> u64 {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GetLastError, ERROR_NO_MORE_FILES};
    use windows::Win32::Storage::FileSystem::{
        FindClose, FindFirstFileW, FindNextFileW, FILE_ATTRIBUTE_DIRECTORY,
        FILE_ATTRIBUTE_REPARSE_POINT, WIN32_FIND_DATAW,
    };

    let root_ext = to_extended_path(dir);
    let mut stack = vec![root_ext];
    let mut total = 0u64;

    while let Some(cur) = stack.pop() {
        let mut pattern: Vec<u16> = cur.as_os_str().encode_wide().collect();
        if !pattern.ends_with(&[b'\\' as u16]) {
            pattern.push(b'\\' as u16);
        }
        pattern.push(b'*' as u16);
        pattern.push(0);

        let mut data = WIN32_FIND_DATAW::default();
        let handle = match unsafe { FindFirstFileW(PCWSTR(pattern.as_ptr()), &mut data) } {
            Ok(h) if !h.is_invalid() => h,
            _ => continue,
        };

        loop {
            let name_len = data
                .cFileName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(data.cFileName.len());
            let name = &data.cFileName[..name_len];
            let is_dot = name == [b'.' as u16] || name == [b'.' as u16, b'.' as u16];
            if !is_dot && (data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) == 0 {
                if (data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0 {
                    stack.push(cur.join(OsString::from_wide(name)));
                } else {
                    let size =
                        (u64::from(data.nFileSizeHigh) << 32) | u64::from(data.nFileSizeLow);
                    total = total.saturating_add(size);
                }
            }

            if unsafe { FindNextFileW(handle, &mut data) }.is_err() {
                let _ = unsafe { GetLastError() == ERROR_NO_MORE_FILES };
                break;
            }
        }

        let _ = unsafe { FindClose(handle) };
    }

    total
}

#[cfg(not(windows))]
fn dir_size_on_disk(dir: &Path) -> u64 {
    let Ok(root_meta) = std::fs::symlink_metadata(dir) else {
        return 0;
    };
    if !root_meta.is_dir() || root_meta.file_type().is_symlink() {
        return 0;
    }

    let mut stack = vec![dir.to_path_buf()];
    let mut total = 0u64;
    while let Some(cur) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{NodeFlags, ScanMode};

    fn create_mock_windows_layout() -> (tempfile::TempDir, BloatRoots) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        let hiberfil = root.join("hiberfil.sys");
        std::fs::write(&hiberfil, vec![1u8; 4096]).unwrap();

        let pagefile = root.join("pagefile.sys");
        std::fs::write(&pagefile, vec![2u8; 8192]).unwrap();

        let swapfile = root.join("swapfile.sys");
        std::fs::write(&swapfile, vec![3u8; 1024]).unwrap();

        let recycle_bin = root.join("$Recycle.Bin");
        std::fs::create_dir_all(recycle_bin.join("S-1-5-21")).unwrap();
        std::fs::write(
            recycle_bin.join("S-1-5-21").join("$R001.bin"),
            vec![4u8; 2048],
        )
        .unwrap();

        let user_temp = root.join("Users").join("Travis").join("Temp");
        std::fs::create_dir_all(&user_temp).unwrap();
        std::fs::write(user_temp.join("cache.tmp"), vec![5u8; 1536]).unwrap();

        let win = root.join("Windows");
        let windows_temp = win.join("Temp");
        std::fs::create_dir_all(&windows_temp).unwrap();
        std::fs::write(windows_temp.join("setup.log"), vec![6u8; 512]).unwrap();

        let windows_update = win.join("SoftwareDistribution").join("Download");
        std::fs::create_dir_all(&windows_update).unwrap();
        std::fs::write(windows_update.join("update.cab"), vec![7u8; 6144]).unwrap();

        let winsxs = win.join("WinSxS");
        std::fs::create_dir_all(winsxs.join("amd64_pkg")).unwrap();
        std::fs::write(winsxs.join("amd64_pkg").join("comp.dll"), vec![8u8; 16384]).unwrap();

        let local_app = root.join("Users").join("Travis").join("AppData").join("Local");
        let wsl_packages_dir = local_app.join("Packages");
        let ubuntu_state = wsl_packages_dir
            .join("CanonicalGroupLimited.Ubuntu_79rhkp1fndgsc")
            .join("LocalState");
        std::fs::create_dir_all(&ubuntu_state).unwrap();
        std::fs::write(ubuntu_state.join("ext4.vhdx"), vec![9u8; 32768]).unwrap();

        // Non-Canonical package with ext4.vhdx should NOT match *Canonical* pattern
        let other_state = wsl_packages_dir.join("SomeOtherApp").join("LocalState");
        std::fs::create_dir_all(&other_state).unwrap();
        std::fs::write(other_state.join("ext4.vhdx"), vec![9u8; 1111]).unwrap();

        let docker_wsl_dir = local_app.join("Docker").join("wsl");
        std::fs::create_dir_all(docker_wsl_dir.join("disk")).unwrap();
        std::fs::write(
            docker_wsl_dir.join("disk").join("docker_data.vhdx"),
            vec![10u8; 4096],
        )
        .unwrap();

        let roots = BloatRoots {
            hiberfil,
            pagefile,
            swapfile,
            recycle_bin,
            user_temp: Some(user_temp),
            windows_temp,
            windows_update,
            winsxs,
            wsl_packages_dir: Some(wsl_packages_dir),
            docker_wsl_dir: Some(docker_wsl_dir),
        };
        (tmp, roots)
    }

    #[test]
    fn inspects_known_bloat_entries_and_provides_safe_commands_without_mutating() {
        let (_tmp, roots) = create_mock_windows_layout();
        let items = inspect_bloat_layout(&roots, None);

        assert_eq!(items.len(), 9);
        assert!(items.windows(2).all(|w| w[0].bytes >= w[1].bytes));

        let by_id: HashMap<&str, &BloatItemDto> =
            items.iter().map(|i| (i.id.as_str(), i)).collect();

        assert_eq!(by_id["hiberfil"].bytes, 4096);
        assert_eq!(
            by_id["hiberfil"].safe_action,
            BloatAction::CopyCommand("powercfg /h off".into())
        );

        assert_eq!(by_id["pagefile"].bytes, 8192);
        assert_eq!(
            by_id["pagefile"].safe_action,
            BloatAction::LaunchTool("sysdm.cpl".into())
        );

        assert_eq!(by_id["swapfile"].bytes, 1024);
        assert_eq!(
            by_id["swapfile"].safe_action,
            BloatAction::LaunchTool("ms-settings:storagesense".into())
        );

        assert_eq!(by_id["recycle_bin"].bytes, 2048);
        assert_eq!(
            by_id["recycle_bin"].safe_action,
            BloatAction::LaunchTool("cleanmgr.exe".into())
        );

        assert_eq!(by_id["user_temp"].bytes, 1536);
        assert!(matches!(
            by_id["user_temp"].safe_action,
            BloatAction::OpenPath(_)
        ));

        assert_eq!(by_id["windows_temp"].bytes, 512);
        assert!(matches!(
            by_id["windows_temp"].safe_action,
            BloatAction::OpenPath(_)
        ));

        assert_eq!(by_id["windows_update"].bytes, 6144);
        assert_eq!(
            by_id["windows_update"].safe_action,
            BloatAction::LaunchTool("cleanmgr.exe".into())
        );

        assert_eq!(by_id["winsxs"].bytes, 16384);
        assert_eq!(
            by_id["winsxs"].safe_action,
            BloatAction::CopyCommand(
                "dism /online /cleanup-image /startcomponentcleanup".into()
            )
        );

        assert_eq!(by_id["wsl_vhdx"].bytes, 32768 + 4096);
        assert_eq!(
            by_id["wsl_vhdx"].safe_action,
            BloatAction::CopyCommand("wsl --shutdown".into())
        );

        // Strictly read-only: files remain untouched on disk
        assert_eq!(std::fs::metadata(&roots.hiberfil).unwrap().len(), 4096);
        assert_eq!(
            std::fs::metadata(roots.winsxs.join("amd64_pkg").join("comp.dll"))
                .unwrap()
                .len(),
            16384
        );
    }

    #[test]
    fn reads_existing_paths_from_scan_store_and_skips_missing_paths_cleanly() {
        let missing_root = PathBuf::from(r"Z:\nonexistent_cuadisk_bloat_root_12345");
        let mut store = ScanStore::new(r"C:\", ScanMode::NtfsMft);
        let root = store.root_id();
        store.add_node(
            root,
            "hiberfil.sys",
            NodeFlags::SYSTEM,
            9_876_543,
            9_876_544,
            0,
            0,
            0,
            1,
        );
        let win = store.add_node(root, "Windows", NodeFlags::DIR, 0, 0, 0, 0, 0, 2);
        let winsxs = store.add_node(win, "WinSxS", NodeFlags::DIR, 0, 0, 0, 0, 0, 3);
        store.add_node(
            winsxs,
            "comp.dll",
            NodeFlags::empty(),
            5_000_000,
            5_001_216,
            0,
            0,
            0,
            4,
        );
        store.finalize_aggregation();

        let roots = BloatRoots {
            hiberfil: PathBuf::from(r"C:\hiberfil.sys"),
            pagefile: missing_root.join("pagefile.sys"),
            swapfile: missing_root.join("swapfile.sys"),
            recycle_bin: missing_root.join("$Recycle.Bin"),
            user_temp: Some(missing_root.join("Temp")),
            windows_temp: missing_root.join("Windows").join("Temp"),
            windows_update: missing_root
                .join("Windows")
                .join("SoftwareDistribution")
                .join("Download"),
            winsxs: PathBuf::from(r"C:\Windows\WinSxS"),
            wsl_packages_dir: Some(missing_root.join("Packages")),
            docker_wsl_dir: Some(missing_root.join("Docker").join("wsl")),
        };

        let items = inspect_bloat_layout(&roots, Some(&store));
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "hiberfil");
        assert_eq!(items[0].bytes, 9_876_543);
        assert_eq!(items[1].id, "winsxs");
        assert_eq!(items[1].bytes, 5_000_000);
    }

    #[cfg(windows)]
    #[test]
    fn reads_wsl_vhdx_and_recycle_bin_from_active_drive_store_without_disk_walk() {
        let missing_root = PathBuf::from(r"Z:\nonexistent_cuadisk_bloat_root_45678");
        let mut store = ScanStore::new(r"D:\", ScanMode::NtfsMft);
        let root = store.root_id();
        let rb = store.add_node(root, "$Recycle.Bin", NodeFlags::DIR, 0, 0, 0, 0, 0, 1);
        store.add_node(rb, "deleted.iso", NodeFlags::empty(), 123_456, 126_976, 0, 0, 0, 2);

        let local = store.add_node(root, "Local", NodeFlags::DIR, 0, 0, 0, 0, 0, 3);
        let pkgs = store.add_node(local, "Packages", NodeFlags::DIR, 0, 0, 0, 0, 0, 4);
        let ubuntu = store.add_node(
            pkgs,
            "CanonicalGroupLimited.Ubuntu22.04LTS_79rhkp1fndgsc",
            NodeFlags::DIR,
            0,
            0,
            0,
            0,
            0,
            5,
        );
        let lstate = store.add_node(ubuntu, "LocalState", NodeFlags::DIR, 0, 0, 0, 0, 0, 6);
        store.add_node(lstate, "ext4.vhdx", NodeFlags::empty(), 400_000, 401_408, 0, 0, 0, 7);

        let docker = store.add_node(local, "Docker", NodeFlags::DIR, 0, 0, 0, 0, 0, 8);
        let wsl = store.add_node(docker, "wsl", NodeFlags::DIR, 0, 0, 0, 0, 0, 9);
        let disk = store.add_node(wsl, "disk", NodeFlags::DIR, 0, 0, 0, 0, 0, 10);
        store.add_node(
            disk,
            "docker_data.vhdx",
            NodeFlags::empty(),
            100_000,
            102_400,
            0,
            0,
            0,
            11,
        );
        store.finalize_aggregation();

        let roots = BloatRoots {
            hiberfil: missing_root.join("hiberfil.sys"),
            pagefile: missing_root.join("pagefile.sys"),
            swapfile: missing_root.join("swapfile.sys"),
            recycle_bin: resolve_recycle_bin_root(Some(&store), Path::new(r"C:\")),
            user_temp: Some(missing_root.join("Temp")),
            windows_temp: missing_root.join("Windows").join("Temp"),
            windows_update: missing_root
                .join("Windows")
                .join("SoftwareDistribution")
                .join("Download"),
            winsxs: missing_root.join("Windows").join("WinSxS"),
            wsl_packages_dir: Some(PathBuf::from(r"D:\Local\Packages")),
            docker_wsl_dir: Some(PathBuf::from(r"D:\Local\Docker\wsl")),
        };
        assert_eq!(roots.recycle_bin, PathBuf::from(r"D:\$Recycle.Bin"));

        let items = inspect_bloat_layout(&roots, Some(&store));
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "wsl_vhdx");
        assert_eq!(items[0].bytes, 500_000);
        assert_eq!(items[0].path, r"D:\Local\Packages\CanonicalGroupLimited.Ubuntu22.04LTS_79rhkp1fndgsc\LocalState\ext4.vhdx");
        assert_eq!(items[1].id, "recycle_bin");
        assert_eq!(items[1].bytes, 123_456);
    }

    #[test]
    fn bloat_dto_serializes_with_camel_case_and_tagged_action() {
        let dto = BloatItemDto {
            id: "hiberfil".into(),
            title: "Hibernation File (hiberfil.sys)".into(),
            path: r"C:\hiberfil.sys".into(),
            bytes: 4096,
            size_label: None,
            explanation_key: "bloat.explain.hiberfil".into(),
            safe_action: BloatAction::CopyCommand("powercfg /h off".into()),
        };
        let json = serde_json::to_string(&dto).unwrap();
        assert!(json.contains("\"explanationKey\""));
        assert!(json.contains("\"safeAction\""));
        assert!(json.contains("\"kind\":\"copyCommand\""));
        assert!(json.contains("\"value\":\"powercfg /h off\""));
        assert!(!json.contains("sizeLabel"));

        // Deserializing legacy JSON without sizeLabel succeeds via #[serde(default)]
        let decoded: BloatItemDto = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, dto);

        let labeled = BloatItemDto {
            size_label: Some("3 snapshots · APFS purgeable".into()),
            ..dto
        };
        let labeled_json = serde_json::to_string(&labeled).unwrap();
        assert!(labeled_json.contains("\"sizeLabel\":\"3 snapshots · APFS purgeable\""));
        assert_eq!(serde_json::from_str::<BloatItemDto>(&labeled_json).unwrap(), labeled);
    }
}
