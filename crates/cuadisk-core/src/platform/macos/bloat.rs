use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::bloat::{BloatAction, BloatItemDto};
use crate::platform::path::{normalize_display_target, split_norm_path, PathStyle};
use crate::store::{NodeFlags, NodeId, ScanMode, ScanStore};

pub const TMUTIL_THIN_COMMAND: &str = "tmutil thinlocalsnapshots / 10000000000 4";
pub const MACOS_STORAGE_SETTINGS_TOOL: &str = "macos-storage-settings";

#[derive(Debug, Clone, Default)]
pub struct MacosBloatRoots {
    pub xcode_derived_data: Option<PathBuf>,
    pub xcode_simulators: Option<PathBuf>,
    pub xcode_device_support: Option<PathBuf>,
    pub docker_raw: Option<PathBuf>,
    pub homebrew_cache: Option<PathBuf>,
    pub user_caches: Option<PathBuf>,
    pub user_trash: Option<PathBuf>,
    pub vm_dir: PathBuf,
}

fn join_root(base: &Path, parts: &[&str]) -> PathBuf {
    let raw = base.to_string_lossy();
    if raw.starts_with('/') {
        let base_norm = normalize_display_target(&raw);
        let rel = parts.join("/");
        if base_norm == "/" {
            PathBuf::from(format!("/{rel}"))
        } else {
            PathBuf::from(format!("{base_norm}/{rel}"))
        }
    } else {
        let mut path = base.to_path_buf();
        for part in parts {
            path.push(part);
        }
        path
    }
}

impl MacosBloatRoots {
    pub fn for_home(home: &Path) -> Self {
        Self {
            xcode_derived_data: Some(join_root(
                home,
                &["Library", "Developer", "Xcode", "DerivedData"],
            )),
            xcode_simulators: Some(join_root(
                home,
                &["Library", "Developer", "CoreSimulator", "Devices"],
            )),
            xcode_device_support: Some(join_root(
                home,
                &["Library", "Developer", "Xcode", "iOS DeviceSupport"],
            )),
            docker_raw: Some(join_root(
                home,
                &[
                    "Library",
                    "Containers",
                    "com.docker.docker",
                    "Data",
                    "vms",
                    "0",
                    "data",
                    "Docker.raw",
                ],
            )),
            homebrew_cache: Some(join_root(home, &["Library", "Caches", "Homebrew"])),
            user_caches: Some(join_root(home, &["Library", "Caches"])),
            user_trash: Some(join_root(home, &[".Trash"])),
            vm_dir: PathBuf::from("/private/var/vm"),
        }
    }

    pub fn default_for_env() -> Self {
        match std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            Some(home) => Self::for_home(Path::new(&home)),
            None => Self {
                vm_dir: PathBuf::from("/private/var/vm"),
                ..Default::default()
            },
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct MacosStoreBloatCache {
    pub roots: MacosBloatRoots,
    pub sizes: HashMap<String, u64>,
    pub vm_swap_bytes: Option<u64>,
}

/// Parses the stdout of `tmutil listlocalsnapshots /` and counts local APFS
/// Time Machine snapshot lines (`com.apple.TimeMachine.*`).
pub fn parse_tmutil_local_snapshots(output: &str) -> usize {
    output
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("com.apple.TimeMachine."))
        .count()
}

/// Captures matching macOS bloat sizes from an in-memory `ScanStore` so the caller
/// can drop any read lock before running disk fallbacks or `tmutil`.
pub fn snapshot_macos_bloat_from_store(store: &ScanStore) -> MacosStoreBloatCache {
    let roots = MacosBloatRoots::default_for_env();
    snapshot_macos_bloat_from_store_with_roots(store, &roots)
}

pub fn snapshot_macos_bloat_from_store_with_roots(
    store: &ScanStore,
    roots: &MacosBloatRoots,
) -> MacosStoreBloatCache {
    let mut cache = MacosStoreBloatCache {
        roots: roots.clone(),
        ..Default::default()
    };

    let fixed_paths: Vec<&Path> = [
        roots.xcode_derived_data.as_deref(),
        roots.xcode_simulators.as_deref(),
        roots.xcode_device_support.as_deref(),
        roots.docker_raw.as_deref(),
        roots.homebrew_cache.as_deref(),
        roots.user_caches.as_deref(),
        roots.user_trash.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect();

    for path in fixed_paths {
        let norm_display = normalize_display_target(&path.to_string_lossy());
        if norm_display.is_empty() {
            continue;
        }
        if let Some(node_id) = find_node_by_path(store, &norm_display) {
            let node = store.node(node_id);
            let bytes = if node
                .flags
                .intersects(NodeFlags::SYMLINK | NodeFlags::CLOUD_OFFLINE)
            {
                0
            } else {
                node.logical_size
            };
            cache.sizes.insert(normalize_path_key(&norm_display), bytes);
        }
    }

    let vm_norm = normalize_display_target(&roots.vm_dir.to_string_lossy());
    if !vm_norm.is_empty()
        && let Some(vm_dir_id) = find_node_by_path(store, &vm_norm)
    {
        let vm_node = store.node(vm_dir_id);
        if vm_node.is_dir() {
            if vm_node
                .flags
                .intersects(NodeFlags::SYMLINK | NodeFlags::CLOUD_OFFLINE)
            {
                cache.vm_swap_bytes = Some(0);
            } else {
                let mut total = 0u64;
                for child in store.children_of(vm_dir_id) {
                    let node = store.node(child);
                    if node.is_tombstoned()
                        || node.is_dir()
                        || node
                            .flags
                            .intersects(NodeFlags::SYMLINK | NodeFlags::CLOUD_OFFLINE)
                    {
                        continue;
                    }
                    if is_vm_swap_filename(store.name(child)) {
                        total = total.saturating_add(node.logical_size);
                    }
                }
                cache.vm_swap_bytes = Some(total);
            }
        }
    }

    cache
}

pub fn inspect_macos_bloat_from_cache(cache: &MacosStoreBloatCache) -> Vec<BloatItemDto> {
    let tm_snapshot_count = query_tmutil_local_snapshot_count();
    inspect_macos_bloat_with_cache(&cache.roots, Some(cache), tm_snapshot_count)
}

pub fn inspect_macos_bloat_layout(
    roots: &MacosBloatRoots,
    store: Option<&ScanStore>,
    tm_snapshot_count: usize,
) -> Vec<BloatItemDto> {
    let cache = store.map(|s| snapshot_macos_bloat_from_store_with_roots(s, roots));
    inspect_macos_bloat_with_cache(roots, cache.as_ref(), tm_snapshot_count)
}

pub fn inspect_macos_bloat(store: Option<&ScanStore>) -> Vec<BloatItemDto> {
    let roots = MacosBloatRoots::default_for_env();
    let tm_snapshot_count = query_tmutil_local_snapshot_count();
    inspect_macos_bloat_layout(&roots, store, tm_snapshot_count)
}

fn inspect_macos_bloat_with_cache(
    roots: &MacosBloatRoots,
    cache: Option<&MacosStoreBloatCache>,
    tm_snapshot_count: usize,
) -> Vec<BloatItemDto> {
    let mut items = Vec::with_capacity(9);

    if let Some(ref path) = roots.xcode_derived_data {
        let display = display_path(path);
        push_if_nonzero(
            &mut items,
            "xcode_derived_data",
            "Xcode DerivedData",
            path,
            lookup_dir_size(path, cache),
            "bloat.explain.macosXcodeDerivedData",
            BloatAction::OpenPath(display),
        );
    }

    if let Some(ref path) = roots.xcode_simulators {
        push_if_nonzero(
            &mut items,
            "xcode_simulators",
            "CoreSimulator Devices",
            path,
            lookup_dir_size(path, cache),
            "bloat.explain.macosXcodeSimulators",
            BloatAction::CopyCommand("xcrun simctl delete unavailable".into()),
        );
    }

    if let Some(ref path) = roots.xcode_device_support {
        let display = display_path(path);
        push_if_nonzero(
            &mut items,
            "xcode_device_support",
            "iOS/watchOS DeviceSupport",
            path,
            lookup_dir_size(path, cache),
            "bloat.explain.macosXcodeDeviceSupport",
            BloatAction::OpenPath(display),
        );
    }

    if tm_snapshot_count >= 1 {
        let suffix = if tm_snapshot_count == 1 { "" } else { "s" };
        items.push(BloatItemDto {
            id: "timemachine_snapshots".to_string(),
            title: "APFS Local Time Machine Snapshots".to_string(),
            path: "/".to_string(),
            bytes: 0,
            size_label: Some(format!(
                "{tm_snapshot_count} snapshot{suffix} · APFS purgeable"
            )),
            explanation_key: "bloat.explain.macosTimeMachineSnapshots".to_string(),
            safe_action: BloatAction::CopyCommand(TMUTIL_THIN_COMMAND.into()),
        });
    }

    if let Some(ref path) = roots.docker_raw {
        push_if_nonzero(
            &mut items,
            "docker_raw",
            "Docker Desktop Virtual Disk (Docker.raw)",
            path,
            lookup_file_size(path, cache),
            "bloat.explain.macosDockerRaw",
            BloatAction::CopyCommand("docker system prune".into()),
        );
    }

    if let Some(ref path) = roots.homebrew_cache {
        push_if_nonzero(
            &mut items,
            "homebrew_cache",
            "Homebrew Download Cache",
            path,
            lookup_dir_size(path, cache),
            "bloat.explain.macosHomebrewCache",
            BloatAction::CopyCommand("brew cleanup --prune=all".into()),
        );
    }

    if let Some(ref path) = roots.user_caches {
        let display = display_path(path);
        push_if_nonzero(
            &mut items,
            "user_caches",
            "User Application Caches",
            path,
            lookup_dir_size(path, cache),
            "bloat.explain.macosUserCaches",
            BloatAction::OpenPath(display),
        );
    }

    if let Some(ref path) = roots.user_trash {
        let display = display_path(path);
        push_if_nonzero(
            &mut items,
            "user_trash",
            "User Trash (~/.Trash)",
            path,
            lookup_dir_size(path, cache),
            "bloat.explain.macosUserTrash",
            BloatAction::OpenPath(display),
        );
    }

    let vm_swap_bytes = match cache.and_then(|c| c.vm_swap_bytes) {
        Some(bytes) => bytes,
        None => measure_vm_swap_on_disk(&roots.vm_dir),
    };
    push_if_nonzero(
        &mut items,
        "vm_swap",
        "macOS VM Swap & Sleep Image",
        &roots.vm_dir,
        vm_swap_bytes,
        "bloat.explain.macosVmSwap",
        BloatAction::LaunchTool(MACOS_STORAGE_SETTINGS_TOOL.into()),
    );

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

#[inline]
fn is_vm_swap_filename(name: &str) -> bool {
    if name.eq_ignore_ascii_case("sleepimage") {
        return true;
    }
    name.len() >= 8 && name.as_bytes()[..8].eq_ignore_ascii_case(b"swapfile")
}

fn measure_vm_swap_on_disk(vm_dir: &Path) -> u64 {
    let Ok(root_meta) = std::fs::symlink_metadata(vm_dir) else {
        return 0;
    };
    if !root_meta.is_dir() || root_meta.file_type().is_symlink() || is_dataless(&root_meta) {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(vm_dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !is_vm_swap_filename(&name.to_string_lossy()) {
            continue;
        }
        total = total.saturating_add(file_size_on_disk(&entry.path()));
    }
    total
}

#[cfg(target_os = "macos")]
fn query_tmutil_local_snapshot_count() -> usize {
    let Ok(output) = std::process::Command::new("/usr/bin/tmutil")
        .args(["listlocalsnapshots", "/"])
        .output()
    else {
        return 0;
    };
    if !output.status.success() {
        return 0;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_tmutil_local_snapshots(&stdout)
}

#[cfg(not(target_os = "macos"))]
fn query_tmutil_local_snapshot_count() -> usize {
    0
}

fn lookup_file_size(path: &Path, cache: Option<&MacosStoreBloatCache>) -> u64 {
    if let Some(c) = cache {
        let key = normalize_path_key(&path.to_string_lossy());
        if let Some(&bytes) = c.sizes.get(&key) {
            return bytes;
        }
    }
    file_size_on_disk(path)
}

fn lookup_dir_size(path: &Path, cache: Option<&MacosStoreBloatCache>) -> u64 {
    if let Some(c) = cache {
        let key = normalize_path_key(&path.to_string_lossy());
        if let Some(&bytes) = c.sizes.get(&key) {
            return bytes;
        }
    }
    dir_size_on_disk(path)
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
    if base_norm.is_empty() || target_norm.is_empty() {
        return None;
    }
    let (base_style, base_unc, base_parts) = split_norm_path(base_norm);
    let (target_style, target_unc, target_parts) = split_norm_path(target_norm);
    if base_style != target_style || base_unc != target_unc {
        return None;
    }
    match base_style {
        PathStyle::Windows if base_parts.is_empty() => return None,
        PathStyle::Posix if !base_norm.starts_with('/') || !target_norm.starts_with('/') => {
            return None;
        }
        _ => {}
    }
    if target_parts.len() < base_parts.len() {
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
        let mut exact_next = None;
        let mut ci_next = None;
        for child in store.children_of(cur) {
            let node = store.node(child);
            if node.is_tombstoned() || (!is_last && !node.is_dir()) {
                continue;
            }
            let name = store.name(child);
            if name == *seg {
                exact_next = Some(child);
                break;
            }
            if ci_next.is_none() && eq_case_insensitive(name, seg) {
                ci_next = Some(child);
            }
        }
        cur = exact_next.or(ci_next)?;
    }

    if store.node(cur).is_tombstoned() {
        None
    } else {
        Some(cur)
    }
}

#[inline]
fn eq_case_insensitive(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(b)
    } else {
        a.to_lowercase() == b.to_lowercase()
    }
}

#[cfg(target_os = "macos")]
#[inline]
fn is_dataless(meta: &std::fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    (meta.st_flags() & crate::platform::macos::scanner::SF_DATALESS) != 0
}

#[cfg(not(target_os = "macos"))]
#[inline]
fn is_dataless(_meta: &std::fs::Metadata) -> bool {
    false
}

fn file_size_on_disk(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() || meta.is_dir() || is_dataless(&meta) {
        return 0;
    }
    meta.len()
}

fn dir_size_on_disk(dir: &Path) -> u64 {
    let Ok(root_meta) = std::fs::symlink_metadata(dir) else {
        return 0;
    };
    if !root_meta.is_dir() || root_meta.file_type().is_symlink() || is_dataless(&root_meta) {
        return 0;
    }

    let mut stack = vec![dir.to_path_buf()];
    let mut total = 0u64;
    while let Some(cur) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() || is_dataless(&meta) {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use super::*;
    use crate::bloat::{
        inspect_system_bloat_from_cache, BloatAction, BloatItemDto, SystemBloatCache,
    };

    #[test]
    fn parse_tmutil_local_snapshots_counts_snapshot_lines() {
        let sample = "\
Snapshots for disk /:
com.apple.TimeMachine.2026-12-27-101500.local
com.apple.TimeMachine.2026-12-28-143000.local
com.apple.TimeMachine.2026-12-29-090000.local
";
        assert_eq!(parse_tmutil_local_snapshots(sample), 3);

        let header_only = "Snapshots for disk /:\n";
        assert_eq!(parse_tmutil_local_snapshots(header_only), 0);
        assert_eq!(parse_tmutil_local_snapshots(""), 0);
    }

    #[test]
    fn inspect_macos_bloat_layout_reports_nonzero_dirs_and_timemachine_size_label() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("Users").join("alice");

        let derived = home.join("Library/Developer/Xcode/DerivedData");
        std::fs::create_dir_all(derived.join("App-abc")).unwrap();
        std::fs::write(derived.join("App-abc/build.o"), vec![1u8; 12_000]).unwrap();

        let homebrew = home.join("Library/Caches/Homebrew");
        std::fs::create_dir_all(&homebrew).unwrap();
        std::fs::write(homebrew.join("pkg.bottle.tar.gz"), vec![2u8; 4_000]).unwrap();

        let docker_raw =
            home.join("Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw");
        std::fs::create_dir_all(docker_raw.parent().unwrap()).unwrap();
        std::fs::write(&docker_raw, vec![3u8; 20_000]).unwrap();

        let trash = home.join(".Trash");
        std::fs::create_dir_all(&trash).unwrap();
        std::fs::write(trash.join("old.zip"), vec![4u8; 2_000]).unwrap();

        let mut roots = MacosBloatRoots::for_home(&home);
        roots.vm_dir = tmp.path().join("private/var/vm");

        let items = inspect_macos_bloat_layout(&roots, None, 3);
        assert!(items.windows(2).all(|w| w[0].bytes >= w[1].bytes));

        let by_id: HashMap<&str, &BloatItemDto> =
            items.iter().map(|i| (i.id.as_str(), i)).collect();

        assert_eq!(by_id["docker_raw"].bytes, 20_000);
        assert_eq!(
            by_id["docker_raw"].explanation_key,
            "bloat.explain.macosDockerRaw"
        );
        assert_eq!(
            by_id["docker_raw"].safe_action,
            BloatAction::CopyCommand("docker system prune".into())
        );

        assert_eq!(by_id["xcode_derived_data"].bytes, 12_000);
        assert_eq!(
            by_id["xcode_derived_data"].explanation_key,
            "bloat.explain.macosXcodeDerivedData"
        );
        assert!(matches!(
            by_id["xcode_derived_data"].safe_action,
            BloatAction::OpenPath(_)
        ));

        assert_eq!(by_id["homebrew_cache"].bytes, 4_000);
        assert_eq!(
            by_id["homebrew_cache"].safe_action,
            BloatAction::CopyCommand("brew cleanup --prune=all".into())
        );

        assert_eq!(by_id["user_caches"].bytes, 4_000);
        assert_eq!(by_id["user_trash"].bytes, 2_000);

        let tm = by_id["timemachine_snapshots"];
        assert_eq!(tm.bytes, 0);
        assert_eq!(
            tm.size_label.as_deref(),
            Some("3 snapshots · APFS purgeable")
        );
        assert_eq!(
            tm.explanation_key,
            "bloat.explain.macosTimeMachineSnapshots"
        );
        assert_eq!(
            tm.safe_action,
            BloatAction::CopyCommand("tmutil thinlocalsnapshots / 10000000000 4".into())
        );

        let tm_json = serde_json::to_string(tm).unwrap();
        assert!(tm_json.contains("\"sizeLabel\":\"3 snapshots · APFS purgeable\""));

        let docker_json = serde_json::to_string(by_id["docker_raw"]).unwrap();
        assert!(
            !docker_json.contains("sizeLabel"),
            "normal byte items must omit sizeLabel in JSON: {docker_json}"
        );
        assert!(PathBuf::from(&by_id["docker_raw"].path).ends_with("Docker.raw"));
    }

    #[test]
    fn inspect_macos_bloat_layout_covers_all_nine_items_and_singular_timemachine() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("Users").join("alice");
        let vm_dir = tmp.path().join("private").join("var").join("vm");

        let mut roots = MacosBloatRoots::for_home(&home);
        roots.vm_dir = vm_dir.clone();

        for (dir, file, size) in [
            (roots.xcode_derived_data.as_ref().unwrap(), "a.o", 9_000),
            (roots.xcode_simulators.as_ref().unwrap(), "sim.dmg", 8_000),
            (roots.xcode_device_support.as_ref().unwrap(), "sym.bin", 7_000),
            (roots.homebrew_cache.as_ref().unwrap(), "brew.tar", 6_000),
            (roots.user_caches.as_ref().unwrap(), "other.cache", 1_000),
            (roots.user_trash.as_ref().unwrap(), "trash.bin", 5_000),
        ] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(file), vec![1u8; size]).unwrap();
        }

        let docker_raw = roots.docker_raw.as_ref().unwrap();
        std::fs::create_dir_all(docker_raw.parent().unwrap()).unwrap();
        std::fs::write(docker_raw, vec![2u8; 10_000]).unwrap();

        std::fs::create_dir_all(&vm_dir).unwrap();
        std::fs::write(vm_dir.join("swapfile0"), vec![3u8; 3_000]).unwrap();
        std::fs::write(vm_dir.join("sleepimage"), vec![4u8; 1_500]).unwrap();
        // Unrelated file in vm_dir must be ignored
        std::fs::write(vm_dir.join("other.txt"), vec![5u8; 999]).unwrap();

        let items = inspect_macos_bloat_layout(&roots, None, 1);
        assert_eq!(items.len(), 9);
        assert!(items.windows(2).all(|w| w[0].bytes >= w[1].bytes));

        let by_id: HashMap<&str, &BloatItemDto> =
            items.iter().map(|i| (i.id.as_str(), i)).collect();

        assert_eq!(by_id["vm_swap"].bytes, 4_500);
        assert_eq!(by_id["vm_swap"].explanation_key, "bloat.explain.macosVmSwap");
        assert_eq!(
            by_id["vm_swap"].safe_action,
            BloatAction::LaunchTool("macos-storage-settings".into())
        );

        assert_eq!(
            by_id["xcode_simulators"].safe_action,
            BloatAction::CopyCommand("xcrun simctl delete unavailable".into())
        );
        assert_eq!(
            by_id["xcode_simulators"].explanation_key,
            "bloat.explain.macosXcodeSimulators"
        );
        assert_eq!(
            by_id["xcode_device_support"].explanation_key,
            "bloat.explain.macosXcodeDeviceSupport"
        );
        assert_eq!(
            by_id["timemachine_snapshots"].size_label.as_deref(),
            Some("1 snapshot · APFS purgeable")
        );

        // Zero snapshots omits timemachine_snapshots completely
        let no_tm = inspect_macos_bloat_layout(&roots, None, 0);
        assert_eq!(no_tm.len(), 8);
        assert!(no_tm.iter().all(|i| i.id != "timemachine_snapshots"));
    }

    #[test]
    fn reuses_posix_scan_store_sizes_without_disk_fallback() {
        let mut store = ScanStore::new("/", ScanMode::Apfs);
        let root = store.root_id();

        let users = store.add_node(
            root,
            "nonexistent_cuadisk_macos_home",
            NodeFlags::DIR,
            0,
            0,
            0,
            0,
            0,
            1,
        );
        let alice = store.add_node(users, "alice", NodeFlags::DIR, 0, 0, 0, 0, 0, 2);
        let library = store.add_node(alice, "Library", NodeFlags::DIR, 0, 0, 0, 0, 0, 3);
        let dev = store.add_node(library, "Developer", NodeFlags::DIR, 0, 0, 0, 0, 0, 4);
        let xcode = store.add_node(dev, "Xcode", NodeFlags::DIR, 0, 0, 0, 0, 0, 5);
        let derived = store.add_node(xcode, "DerivedData", NodeFlags::DIR, 0, 0, 0, 0, 0, 6);
        store.add_node(derived, "app.o", NodeFlags::empty(), 5_555_000, 5_558_272, 0, 0, 0, 7);

        let private = store.add_node(root, "private", NodeFlags::DIR, 0, 0, 0, 0, 0, 8);
        let var = store.add_node(private, "var", NodeFlags::DIR, 0, 0, 0, 0, 0, 9);
        let vm = store.add_node(var, "vm", NodeFlags::DIR, 0, 0, 0, 0, 0, 10);
        store.add_node(vm, "swapfile0", NodeFlags::empty(), 1_048_576, 1_048_576, 0, 0, 0, 11);
        store.add_node(vm, "sleepimage", NodeFlags::empty(), 2_097_152, 2_097_152, 0, 0, 0, 12);
        store.add_node(vm, "ignored.log", NodeFlags::empty(), 999, 4096, 0, 0, 0, 13);

        store.finalize_aggregation();

        let mut roots =
            MacosBloatRoots::for_home(Path::new("/nonexistent_cuadisk_macos_home/alice"));
        roots.vm_dir = PathBuf::from("/private/var/vm");

        let cache = snapshot_macos_bloat_from_store_with_roots(&store, &roots);
        let items = inspect_system_bloat_from_cache(&SystemBloatCache::Macos(cache));

        let by_id: HashMap<&str, &BloatItemDto> =
            items.iter().map(|i| (i.id.as_str(), i)).collect();

        assert_eq!(by_id["xcode_derived_data"].bytes, 5_555_000);
        assert_eq!(by_id["vm_swap"].bytes, 3_145_728);
        assert_eq!(by_id["vm_swap"].path, "/private/var/vm");
    }

    #[test]
    fn macos_bloat_roots_for_home_preserves_posix_separators_without_backslashes() {
        let roots = MacosBloatRoots::for_home(Path::new("/Users/alice"));
        let derived = roots
            .xcode_derived_data
            .as_ref()
            .unwrap()
            .to_string_lossy();
        assert!(!derived.contains('\\'), "unexpected backslash in {derived}");
        assert_eq!(derived, "/Users/alice/Library/Developer/Xcode/DerivedData");

        for (label, path) in [
            ("xcode_simulators", roots.xcode_simulators.as_deref()),
            ("xcode_device_support", roots.xcode_device_support.as_deref()),
            ("docker_raw", roots.docker_raw.as_deref()),
            ("homebrew_cache", roots.homebrew_cache.as_deref()),
            ("user_caches", roots.user_caches.as_deref()),
            ("user_trash", roots.user_trash.as_deref()),
            ("vm_dir", Some(roots.vm_dir.as_path())),
        ] {
            let s = path.unwrap().to_string_lossy();
            assert!(!s.contains('\\'), "unexpected backslash in {label}: {s}");
            assert!(s.starts_with('/'), "expected POSIX path for {label}: {s}");
        }
    }

    #[test]
    fn store_snapshot_zeroes_cloud_offline_and_symlink_bloat_nodes() {
        let mut store = ScanStore::new("/", ScanMode::Apfs);
        let root = store.root_id();

        let base = store.add_node(
            root,
            "nonexistent_cuadisk_macos_flags",
            NodeFlags::DIR,
            0,
            0,
            0,
            0,
            0,
            1,
        );
        let alice = store.add_node(base, "alice", NodeFlags::DIR, 0, 0, 0, 0, 0, 2);
        let library = store.add_node(alice, "Library", NodeFlags::DIR, 0, 0, 0, 0, 0, 3);

        // Normal Xcode DerivedData -> kept
        let dev = store.add_node(library, "Developer", NodeFlags::DIR, 0, 0, 0, 0, 0, 4);
        let xcode = store.add_node(dev, "Xcode", NodeFlags::DIR, 0, 0, 0, 0, 0, 5);
        let derived = store.add_node(xcode, "DerivedData", NodeFlags::DIR, 0, 0, 0, 0, 0, 6);
        store.add_node(derived, "ok.o", NodeFlags::empty(), 4_096, 4_096, 0, 0, 0, 7);

        // CLOUD_OFFLINE directory -> zeroed and omitted
        let core_sim = store.add_node(dev, "CoreSimulator", NodeFlags::DIR, 0, 0, 0, 0, 0, 8);
        let devices = store.add_node(
            core_sim,
            "Devices",
            NodeFlags::DIR | NodeFlags::CLOUD_OFFLINE,
            0,
            0,
            0,
            0,
            0,
            9,
        );
        store.add_node(devices, "sim.dmg", NodeFlags::empty(), 999_999, 0, 0, 0, 0, 10);

        // SYMLINK directory -> zeroed and omitted
        let caches = store.add_node(library, "Caches", NodeFlags::DIR, 0, 0, 0, 0, 0, 11);
        let homebrew = store.add_node(
            caches,
            "Homebrew",
            NodeFlags::DIR | NodeFlags::SYMLINK,
            0,
            0,
            0,
            0,
            0,
            12,
        );
        store.add_node(homebrew, "bottle.tar", NodeFlags::empty(), 888_888, 0, 0, 0, 0, 13);

        // CLOUD_OFFLINE file -> zeroed and omitted
        let containers = store.add_node(library, "Containers", NodeFlags::DIR, 0, 0, 0, 0, 0, 14);
        let com_docker = store.add_node(
            containers,
            "com.docker.docker",
            NodeFlags::DIR,
            0,
            0,
            0,
            0,
            0,
            15,
        );
        let data_a = store.add_node(com_docker, "Data", NodeFlags::DIR, 0, 0, 0, 0, 0, 16);
        let vms = store.add_node(data_a, "vms", NodeFlags::DIR, 0, 0, 0, 0, 0, 17);
        let zero = store.add_node(vms, "0", NodeFlags::DIR, 0, 0, 0, 0, 0, 18);
        let data_b = store.add_node(zero, "data", NodeFlags::DIR, 0, 0, 0, 0, 0, 19);
        store.add_node(
            data_b,
            "Docker.raw",
            NodeFlags::CLOUD_OFFLINE,
            777_777,
            0,
            0,
            0,
            0,
            20,
        );

        // SYMLINK vm_dir -> zeroed and omitted
        let private = store.add_node(root, "private", NodeFlags::DIR, 0, 0, 0, 0, 0, 21);
        let var = store.add_node(private, "var", NodeFlags::DIR, 0, 0, 0, 0, 0, 22);
        let vm = store.add_node(
            var,
            "vm",
            NodeFlags::DIR | NodeFlags::SYMLINK,
            0,
            0,
            0,
            0,
            0,
            23,
        );
        store.add_node(vm, "swapfile0", NodeFlags::empty(), 666_666, 0, 0, 0, 0, 24);

        store.finalize_aggregation();

        let mut roots =
            MacosBloatRoots::for_home(Path::new("/nonexistent_cuadisk_macos_flags/alice"));
        roots.vm_dir = PathBuf::from("/private/var/vm");

        let items = inspect_macos_bloat_layout(&roots, Some(&store), 0);
        let by_id: HashMap<&str, &BloatItemDto> =
            items.iter().map(|i| (i.id.as_str(), i)).collect();

        assert_eq!(by_id["xcode_derived_data"].bytes, 4_096);
        assert!(!by_id.contains_key("xcode_simulators"));
        assert!(!by_id.contains_key("homebrew_cache"));
        assert!(!by_id.contains_key("docker_raw"));
        assert!(!by_id.contains_key("vm_swap"));
    }
}
