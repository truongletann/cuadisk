use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::platform::path::{normalize_display_target, split_norm_path, PathStyle};
#[cfg(windows)]
use crate::scanner::{ScanCancelToken, ScanOptions};
use crate::store::{NodeFlags, NodeId, ScanMode, ScanStore};

const SECONDS_PER_DAY: i64 = 86_400;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevArtifactDto {
    pub node_id: Option<u32>,
    pub project_name: String,
    pub project_path: String,
    pub artifact_path: String,
    pub kind: String,
    pub logical_size: u64,
    pub allocated_size: u64,
    pub last_source_activity_secs: i64,
    pub stale_days: u32,
    pub is_global_cache: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct GlobalCacheSpec {
    pub kind: &'static str,
    pub display_name: &'static str,
    pub path: String,
}

#[derive(Debug, Default, Clone, Copy)]
struct DirMarkers {
    has_package_json: bool,
    has_cargo_toml: bool,
    has_pom_xml: bool,
    has_web_config: bool,
    has_python_project_file: bool,
    has_py_file: bool,
    has_gradle_marker: bool,
    has_dotnet_proj: bool,
}

struct PendingArtifact {
    artifact_id: NodeId,
    project_dir: NodeId,
    kind: &'static str,
}

#[derive(Debug, Clone)]
pub struct DevSweeperSnapshot {
    pub items: Vec<DevArtifactDto>,
    pub(crate) pending_caches: Vec<GlobalCacheSpec>,
}

pub fn find_dev_artifacts(
    store: &ScanStore,
    scope: NodeId,
    now_secs: i64,
    min_stale_days: u32,
    include_global_caches: bool,
) -> Vec<DevArtifactDto> {
    let snapshot =
        snapshot_dev_sweeper_from_store(store, scope, now_secs, min_stale_days, include_global_caches);
    measure_off_store_global_caches(snapshot, now_secs)
}

pub fn snapshot_dev_sweeper_from_store(
    store: &ScanStore,
    scope: NodeId,
    now_secs: i64,
    min_stale_days: u32,
    include_global_caches: bool,
) -> DevSweeperSnapshot {
    let specs = if include_global_caches {
        default_global_cache_specs()
    } else {
        Vec::new()
    };
    snapshot_dev_sweeper_with_caches(store, scope, now_secs, min_stale_days, &specs)
}

#[cfg(test)]
pub(crate) fn find_dev_artifacts_with_caches(
    store: &ScanStore,
    scope: NodeId,
    now_secs: i64,
    min_stale_days: u32,
    cache_specs: &[GlobalCacheSpec],
) -> Vec<DevArtifactDto> {
    let snapshot =
        snapshot_dev_sweeper_with_caches(store, scope, now_secs, min_stale_days, cache_specs);
    measure_off_store_global_caches(snapshot, now_secs)
}

pub(crate) fn snapshot_dev_sweeper_with_caches(
    store: &ScanStore,
    scope: NodeId,
    now_secs: i64,
    min_stale_days: u32,
    cache_specs: &[GlobalCacheSpec],
) -> DevSweeperSnapshot {
    let mut items = Vec::new();

    if scope.is_some() && scope.index() < store.len() {
        let scope_node = store.node(scope);
        if !scope_node.is_tombstoned() && scope_node.is_dir() {
            collect_in_store_artifacts(store, scope, now_secs, min_stale_days, &mut items);
        }
    }

    let mut pending_caches = Vec::new();
    for spec in cache_specs {
        let norm_path = normalize_display_target(&spec.path);
        if norm_path.is_empty() {
            continue;
        }
        if let Some(node_id) = find_dir_node_by_path(store, &norm_path) {
            let node = store.node(node_id);
            if node.logical_size == 0 {
                continue;
            }
            let last_activity = if node.max_mtime_secs != 0 {
                node.max_mtime_secs
            } else {
                node.mtime_secs
            };
            let artifact_path = store.node_path(node_id);
            items.push(DevArtifactDto {
                node_id: Some(node_id.0),
                project_name: spec.display_name.to_string(),
                project_path: artifact_path.clone(),
                artifact_path,
                kind: spec.kind.to_string(),
                logical_size: node.logical_size,
                allocated_size: node.allocated_size,
                last_source_activity_secs: last_activity,
                stale_days: compute_stale_days(now_secs, last_activity),
                is_global_cache: true,
            });
        } else {
            pending_caches.push(GlobalCacheSpec {
                kind: spec.kind,
                display_name: spec.display_name,
                path: norm_path,
            });
        }
    }

    DevSweeperSnapshot {
        items,
        pending_caches,
    }
}

pub fn measure_off_store_global_caches(
    mut snapshot: DevSweeperSnapshot,
    now_secs: i64,
) -> Vec<DevArtifactDto> {
    for spec in snapshot.pending_caches {
        if let Some((logical_size, allocated_size, last_activity)) = measure_dir_on_disk(&spec.path)
        {
            if logical_size == 0 {
                continue;
            }
            snapshot.items.push(DevArtifactDto {
                node_id: None,
                project_name: spec.display_name.to_string(),
                project_path: spec.path.clone(),
                artifact_path: spec.path,
                kind: spec.kind.to_string(),
                logical_size,
                allocated_size,
                last_source_activity_secs: last_activity,
                stale_days: compute_stale_days(now_secs, last_activity),
                is_global_cache: true,
            });
        }
    }

    snapshot.items.sort_by(|a, b| {
        b.logical_size
            .cmp(&a.logical_size)
            .then_with(|| a.artifact_path.cmp(&b.artifact_path))
    });
    snapshot.items
}

fn collect_in_store_artifacts(
    store: &ScanStore,
    scope: NodeId,
    now_secs: i64,
    min_stale_days: u32,
    out: &mut Vec<DevArtifactDto>,
) {
    let initial_py_root = find_ancestor_python_root(store, scope);
    let mut stack = vec![(scope, initial_py_root)];
    let mut pending = Vec::new();
    let mut matched_artifact_ids = HashSet::new();

    while let Some((dir_id, inherited_py_root)) = stack.pop() {
        let mut markers = DirMarkers::default();
        let mut subdirs = Vec::new();

        for child in store.children_of(dir_id) {
            let node = store.node(child);
            if node.is_dir() {
                if !node.flags.intersects(NodeFlags::REPARSE | NodeFlags::SYMLINK) {
                    subdirs.push(child);
                }
            } else {
                record_file_marker(store, child, &mut markers);
            }
        }

        let py_root_for_children = if markers.has_python_project_file {
            Some(dir_id)
        } else {
            inherited_py_root
        };

        for child_dir in subdirs {
            let dir_name = store.name(child_dir);
            if let Some(kind) = canonical_artifact_kind(dir_name)
                && let Some(project_dir) =
                    verify_artifact_project(kind, dir_id, &markers, inherited_py_root)
            {
                matched_artifact_ids.insert(child_dir);
                pending.push(PendingArtifact {
                    artifact_id: child_dir,
                    project_dir,
                    kind,
                });
                continue;
            }
            stack.push((child_dir, py_root_for_children));
        }
    }

    let mut project_activity_cache: HashMap<NodeId, i64> = HashMap::new();
    for item in pending {
        let last_activity = *project_activity_cache
            .entry(item.project_dir)
            .or_insert_with(|| {
                compute_last_source_activity(store, item.project_dir, &matched_artifact_ids)
            });
        let stale_days = compute_stale_days(now_secs, last_activity);
        if stale_days < min_stale_days {
            continue;
        }

        let artifact_node = store.node(item.artifact_id);
        let project_path = store.node_path(item.project_dir);
        let project_name = extract_project_name(store, item.project_dir, &project_path);

        out.push(DevArtifactDto {
            node_id: Some(item.artifact_id.0),
            project_name,
            project_path,
            artifact_path: store.node_path(item.artifact_id),
            kind: item.kind.to_string(),
            logical_size: artifact_node.logical_size,
            allocated_size: artifact_node.allocated_size,
            last_source_activity_secs: last_activity,
            stale_days,
            is_global_cache: false,
        });
    }
}

fn find_ancestor_python_root(store: &ScanStore, scope: NodeId) -> Option<NodeId> {
    let mut cur = store.node(scope).parent;
    while cur.is_some() && cur.index() < store.len() {
        let cnode = store.node(cur);
        if !cnode.is_tombstoned() && cnode.is_dir() {
            for child in store.children_of(cur) {
                if !store.node(child).is_dir() {
                    let name = store.name(child);
                    if name.eq_ignore_ascii_case("pyproject.toml")
                        || name.eq_ignore_ascii_case("requirements.txt")
                    {
                        return Some(cur);
                    }
                }
            }
        }
        cur = cnode.parent;
    }
    None
}

fn record_file_marker(store: &ScanStore, file_id: NodeId, markers: &mut DirMarkers) {
    let name = store.name(file_id);
    if name.eq_ignore_ascii_case("package.json") {
        markers.has_package_json = true;
    } else if name.eq_ignore_ascii_case("cargo.toml") {
        markers.has_cargo_toml = true;
    } else if name.eq_ignore_ascii_case("pom.xml") {
        markers.has_pom_xml = true;
    } else if name.eq_ignore_ascii_case("wrangler.toml")
        || name.eq_ignore_ascii_case("wrangler.jsonc")
        || starts_with_ignore_ascii_case(name, "vite.config.")
    {
        markers.has_web_config = true;
    } else if name.eq_ignore_ascii_case("pyproject.toml")
        || name.eq_ignore_ascii_case("requirements.txt")
    {
        markers.has_python_project_file = true;
    } else if name.eq_ignore_ascii_case("build.gradle")
        || name.eq_ignore_ascii_case("build.gradle.kts")
        || starts_with_ignore_ascii_case(name, "settings.gradle")
    {
        markers.has_gradle_marker = true;
    }

    let ext = store.extension(file_id);
    if ext.eq_ignore_ascii_case("py") {
        markers.has_py_file = true;
    } else if ext.eq_ignore_ascii_case("csproj") || ext.eq_ignore_ascii_case("fsproj") {
        markers.has_dotnet_proj = true;
    }
}

#[inline]
fn starts_with_ignore_ascii_case(haystack: &str, ascii_prefix: &str) -> bool {
    haystack
        .as_bytes()
        .get(..ascii_prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(ascii_prefix.as_bytes()))
}

fn canonical_artifact_kind(name: &str) -> Option<&'static str> {
    if name.eq_ignore_ascii_case("node_modules") {
        Some("node_modules")
    } else if name.eq_ignore_ascii_case("target") {
        Some("target")
    } else if name.eq_ignore_ascii_case(".next") {
        Some(".next")
    } else if name.eq_ignore_ascii_case(".nuxt") {
        Some(".nuxt")
    } else if name.eq_ignore_ascii_case(".svelte-kit") {
        Some(".svelte-kit")
    } else if name.eq_ignore_ascii_case(".turbo") {
        Some(".turbo")
    } else if name.eq_ignore_ascii_case(".parcel-cache") {
        Some(".parcel-cache")
    } else if name.eq_ignore_ascii_case(".wrangler") {
        Some(".wrangler")
    } else if name.eq_ignore_ascii_case("dist") {
        Some("dist")
    } else if name.eq_ignore_ascii_case("build") {
        Some("build")
    } else if name.eq_ignore_ascii_case(".venv") {
        Some(".venv")
    } else if name.eq_ignore_ascii_case("venv") {
        Some("venv")
    } else if name.eq_ignore_ascii_case("__pycache__") {
        Some("__pycache__")
    } else if name.eq_ignore_ascii_case(".pytest_cache") {
        Some(".pytest_cache")
    } else if name.eq_ignore_ascii_case(".mypy_cache") {
        Some(".mypy_cache")
    } else if name.eq_ignore_ascii_case(".gradle") {
        Some(".gradle")
    } else if name.eq_ignore_ascii_case("bin") {
        Some("bin")
    } else if name.eq_ignore_ascii_case("obj") {
        Some("obj")
    } else {
        None
    }
}

fn verify_artifact_project(
    kind: &str,
    dir_id: NodeId,
    markers: &DirMarkers,
    inherited_py_root: Option<NodeId>,
) -> Option<NodeId> {
    match kind {
        "node_modules" => markers.has_package_json.then_some(dir_id),
        "target" => (markers.has_cargo_toml || markers.has_pom_xml).then_some(dir_id),
        ".next" | ".nuxt" | ".svelte-kit" | ".turbo" | ".parcel-cache" | ".wrangler" | "dist" => {
            (markers.has_package_json || markers.has_web_config).then_some(dir_id)
        }
        "build" => (markers.has_package_json || markers.has_web_config || markers.has_gradle_marker)
            .then_some(dir_id),
        ".gradle" => markers.has_gradle_marker.then_some(dir_id),
        ".venv" | "venv" | ".pytest_cache" | ".mypy_cache" => {
            (markers.has_python_project_file || markers.has_py_file).then_some(dir_id)
        }
        "__pycache__" => {
            if markers.has_python_project_file {
                Some(dir_id)
            } else if markers.has_py_file {
                Some(inherited_py_root.unwrap_or(dir_id))
            } else {
                inherited_py_root
            }
        }
        "bin" | "obj" => markers.has_dotnet_proj.then_some(dir_id),
        _ => None,
    }
}

fn compute_last_source_activity(
    store: &ScanStore,
    project_dir: NodeId,
    matched_artifact_ids: &HashSet<NodeId>,
) -> i64 {
    let mut stack = vec![project_dir];
    let mut latest: Option<i64> = None;

    while let Some(cur) = stack.pop() {
        for child in store.children_of(cur) {
            let node = store.node(child);
            if node.is_dir() {
                if !matched_artifact_ids.contains(&child)
                    && !node.flags.intersects(NodeFlags::REPARSE | NodeFlags::SYMLINK)
                {
                    stack.push(child);
                }
            } else {
                latest = Some(match latest {
                    Some(prev) => prev.max(node.mtime_secs),
                    None => node.mtime_secs,
                });
            }
        }
    }

    latest.unwrap_or_else(|| store.node(project_dir).mtime_secs)
}

#[inline]
fn compute_stale_days(now_secs: i64, last_activity_secs: i64) -> u32 {
    let delta = now_secs.saturating_sub(last_activity_secs).max(0);
    u32::try_from(delta / SECONDS_PER_DAY).unwrap_or(u32::MAX)
}

fn extract_project_name(store: &ScanStore, project_dir: NodeId, project_path: &str) -> String {
    if project_dir != store.root_id() {
        let name = store.name(project_dir);
        if !name.contains(['\\', '/']) {
            return name.to_string();
        }
    }
    let (style, is_unc, parts) = split_norm_path(project_path);
    let is_root = match style {
        PathStyle::Windows if is_unc => parts.len() <= 2,
        PathStyle::Windows => {
            parts.len() == 1
                && parts[0].len() == 2
                && parts[0].as_bytes()[0].is_ascii_alphabetic()
                && parts[0].as_bytes()[1] == b':'
        }
        PathStyle::Posix => parts.is_empty(),
    };
    if !is_root {
        if let Some(last) = parts.last() {
            if !last.is_empty() {
                return (*last).to_string();
            }
        }
    }
    project_path.to_string()
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn macos_global_cache_specs(home: &Path) -> Vec<GlobalCacheSpec> {
    let base = normalize_display_target(&home.to_string_lossy());
    if base.is_empty() {
        return Vec::new();
    }
    let join_posix = |rel: &str| {
        if base == "/" {
            format!("/{rel}")
        } else {
            format!("{base}/{rel}")
        }
    };

    vec![
        GlobalCacheSpec {
            kind: "pip-cache",
            display_name: "pip cache",
            path: join_posix("Library/Caches/pip"),
        },
        GlobalCacheSpec {
            kind: "uv-cache",
            display_name: "uv cache",
            path: join_posix("Library/Caches/uv"),
        },
        GlobalCacheSpec {
            kind: "homebrew-cache",
            display_name: "Homebrew cache",
            path: join_posix("Library/Caches/Homebrew"),
        },
        GlobalCacheSpec {
            kind: "pnpm-store",
            display_name: "pnpm store",
            path: join_posix("Library/pnpm/store"),
        },
        GlobalCacheSpec {
            kind: "npm-cache",
            display_name: "npm cache",
            path: join_posix(".npm/_cacache"),
        },
        GlobalCacheSpec {
            kind: "cargo-cache",
            display_name: "Cargo registry cache",
            path: join_posix(".cargo/registry/cache"),
        },
        GlobalCacheSpec {
            kind: "gradle-caches",
            display_name: "Gradle caches",
            path: join_posix(".gradle/caches"),
        },
        GlobalCacheSpec {
            kind: "nuget-packages",
            display_name: "NuGet packages",
            path: join_posix(".nuget/packages"),
        },
        GlobalCacheSpec {
            kind: "xcode-derived-data",
            display_name: "Xcode DerivedData",
            path: join_posix("Library/Developer/Xcode/DerivedData"),
        },
    ]
}

fn default_global_cache_specs() -> Vec<GlobalCacheSpec> {
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(|home| macos_global_cache_specs(Path::new(&home)))
            .unwrap_or_default()
    }

    #[cfg(windows)]
    {
        let mut specs = Vec::new();
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
            let base = Path::new(&local_app_data);
            if !base.as_os_str().is_empty() {
                specs.push(GlobalCacheSpec {
                    kind: "npm-cache",
                    display_name: "npm cache",
                    path: base.join("npm-cache").to_string_lossy().to_string(),
                });
                specs.push(GlobalCacheSpec {
                    kind: "pnpm-store",
                    display_name: "pnpm store",
                    path: base.join("pnpm").join("store").to_string_lossy().to_string(),
                });
                specs.push(GlobalCacheSpec {
                    kind: "pip-cache",
                    display_name: "pip cache",
                    path: base.join("pip").join("cache").to_string_lossy().to_string(),
                });
                specs.push(GlobalCacheSpec {
                    kind: "uv-cache",
                    display_name: "uv cache",
                    path: base.join("uv").join("cache").to_string_lossy().to_string(),
                });
            }
        }
        if let Some(user_profile) = std::env::var_os("USERPROFILE") {
            let base = Path::new(&user_profile);
            if !base.as_os_str().is_empty() {
                specs.push(GlobalCacheSpec {
                    kind: "cargo-cache",
                    display_name: "Cargo registry cache",
                    path: base
                        .join(".cargo")
                        .join("registry")
                        .join("cache")
                        .to_string_lossy()
                        .to_string(),
                });
                specs.push(GlobalCacheSpec {
                    kind: "nuget-packages",
                    display_name: "NuGet packages",
                    path: base
                        .join(".nuget")
                        .join("packages")
                        .to_string_lossy()
                        .to_string(),
                });
                specs.push(GlobalCacheSpec {
                    kind: "gradle-caches",
                    display_name: "Gradle caches",
                    path: base
                        .join(".gradle")
                        .join("caches")
                        .to_string_lossy()
                        .to_string(),
                });
            }
        }
        specs
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Vec::new()
    }
}

fn find_dir_node_by_path(store: &ScanStore, target_norm: &str) -> Option<NodeId> {
    if store.is_empty() || store.node(store.root_id()).is_tombstoned() {
        return None;
    }

    if store.scan_mode() == ScanMode::Combined {
        for top_id in store.children_of(store.root_id()) {
            let top_node = store.node(top_id);
            if !top_node.is_dir() {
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
    for seg in &target_parts[base_parts.len()..] {
        let mut exact_next = None;
        let mut ci_next = None;
        for child in store.children_of(cur) {
            let node = store.node(child);
            if !node.is_dir() {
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
    if store.node(cur).is_dir() && !store.node(cur).is_tombstoned() {
        Some(cur)
    } else {
        None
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

#[cfg(windows)]
fn measure_dir_on_disk(dir_path: &str) -> Option<(u64, u64, i64)> {
    let path = Path::new(dir_path);
    if !path.is_dir() {
        return None;
    }
    let opts = ScanOptions {
        targets: vec![dir_path.to_string()],
        prefer_mft: false,
        exclude_patterns: Vec::new(),
    };
    let cancel = ScanCancelToken::new();
    let cache_store = crate::scanner::win32_walker::walk_targets(&opts, &cancel, |_| {}).ok()?;
    let root = cache_store.node(cache_store.root_id());
    if root.logical_size == 0 {
        return None;
    }
    let mtime = if root.max_mtime_secs != 0 {
        root.max_mtime_secs
    } else {
        dir_mtime_unix_secs(path).unwrap_or(0)
    };
    Some((root.logical_size, root.allocated_size, mtime))
}

#[cfg(not(windows))]
fn measure_dir_on_disk(dir_path: &str) -> Option<(u64, u64, i64)> {
    let path = Path::new(dir_path);
    if !path.is_dir() {
        return None;
    }
    let mut stack = vec![path.to_path_buf()];
    let mut logical = 0u64;
    let mut max_mtime = dir_mtime_unix_secs(path).unwrap_or(0);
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
            if let Ok(modified) = meta.modified() {
                if let Ok(dur) = modified.duration_since(UNIX_EPOCH) {
                    max_mtime = max_mtime.max(dur.as_secs() as i64);
                }
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                logical = logical.saturating_add(meta.len());
            }
        }
    }
    if logical == 0 {
        None
    } else {
        Some((logical, logical, max_mtime))
    }
}

fn dir_mtime_unix_secs(path: &Path) -> Option<i64> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let dur = modified.duration_since(UNIX_EPOCH).ok()?;
    Some(dur.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{NodeFlags, ScanMode};

    const DAY: i64 = 86_400;
    const NOW_SECS: i64 = 1_760_000_000;

    fn build_dev_sweeper_fixture() -> ScanStore {
        let mut store = ScanStore::new(r"D:\Projects", ScanMode::Win32);
        let root = store.root_id();

        // Project A: package.json (40d ago) + src/index.ts (40d ago) + node_modules (1d ago) + nested node_modules
        let proj_a = store.add_node(
            root,
            "app-a",
            NodeFlags::DIR,
            0,
            0,
            NOW_SECS - 40 * DAY,
            NOW_SECS - 40 * DAY,
            NOW_SECS - 40 * DAY,
            0,
        );
        store.add_node(
            proj_a,
            "package.json",
            NodeFlags::empty(),
            512,
            4096,
            NOW_SECS - 40 * DAY,
            NOW_SECS - 40 * DAY,
            NOW_SECS - 40 * DAY,
            0,
        );
        let src_a = store.add_node(
            proj_a,
            "src",
            NodeFlags::DIR,
            0,
            0,
            NOW_SECS - 40 * DAY,
            NOW_SECS - 40 * DAY,
            NOW_SECS - 40 * DAY,
            0,
        );
        store.add_node(
            src_a,
            "index.ts",
            NodeFlags::empty(),
            1024,
            4096,
            NOW_SECS - 40 * DAY,
            NOW_SECS - 40 * DAY,
            NOW_SECS - 40 * DAY,
            0,
        );

        let nm = store.add_node(
            proj_a,
            "node_modules",
            NodeFlags::DIR,
            0,
            0,
            NOW_SECS - DAY,
            NOW_SECS - DAY,
            NOW_SECS - DAY,
            0,
        );
        let pkg = store.add_node(
            nm,
            "pkg",
            NodeFlags::DIR,
            0,
            0,
            NOW_SECS - DAY,
            NOW_SECS - DAY,
            NOW_SECS - DAY,
            0,
        );
        store.add_node(
            pkg,
            "package.json",
            NodeFlags::empty(),
            256,
            4096,
            NOW_SECS - DAY,
            NOW_SECS - DAY,
            NOW_SECS - DAY,
            0,
        );
        let nested_nm = store.add_node(
            pkg,
            "node_modules",
            NodeFlags::DIR,
            0,
            0,
            NOW_SECS - DAY,
            NOW_SECS - DAY,
            NOW_SECS - DAY,
            0,
        );
        store.add_node(
            nested_nm,
            "dep.js",
            NodeFlags::empty(),
            10_000,
            12_288,
            NOW_SECS - DAY,
            NOW_SECS - DAY,
            NOW_SECS - DAY,
            0,
        );

        // Plain folder B: dist/ without package.json -> MUST NOT match
        let plain_b = store.add_node(
            root,
            "plain-b",
            NodeFlags::DIR,
            0,
            0,
            NOW_SECS - 60 * DAY,
            NOW_SECS - 60 * DAY,
            NOW_SECS - 60 * DAY,
            0,
        );
        store.add_node(
            plain_b,
            "notes.txt",
            NodeFlags::empty(),
            100,
            4096,
            NOW_SECS - 60 * DAY,
            NOW_SECS - 60 * DAY,
            NOW_SECS - 60 * DAY,
            0,
        );
        let dist_b = store.add_node(
            plain_b,
            "dist",
            NodeFlags::DIR,
            0,
            0,
            NOW_SECS - 60 * DAY,
            NOW_SECS - 60 * DAY,
            NOW_SECS - 60 * DAY,
            0,
        );
        store.add_node(
            dist_b,
            "bundle.bin",
            NodeFlags::empty(),
            20_000,
            20_480,
            NOW_SECS - 60 * DAY,
            NOW_SECS - 60 * DAY,
            NOW_SECS - 60 * DAY,
            0,
        );

        store.finalize_aggregation();
        store
    }

    #[test]
    fn detects_verified_artifacts_skips_unmarked_dist_and_nested_node_modules() {
        let store = build_dev_sweeper_fixture();
        let hits = find_dev_artifacts(&store, store.root_id(), NOW_SECS, 30, false);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].kind, "node_modules");
        assert!(hits[0].stale_days >= 40);
        assert_eq!(hits[0].project_name, "app-a");
        assert_eq!(hits[0].project_path, r"D:\Projects\app-a");
        assert_eq!(hits[0].artifact_path, r"D:\Projects\app-a\node_modules");
        assert_eq!(hits[0].logical_size, 10_256);
        assert!(!hits[0].is_global_cache);
        assert!(hits[0].node_id.is_some());
    }

    #[test]
    fn detects_rust_and_maven_targets_and_skips_unmarked_target() {
        let mut store = ScanStore::new(r"D:\Code", ScanMode::Win32);
        let root = store.root_id();

        let rust_proj = store.add_node(root, "rust-app", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            rust_proj,
            "Cargo.toml",
            NodeFlags::empty(),
            400,
            4096,
            NOW_SECS - 35 * DAY,
            0,
            0,
            0,
        );
        let rust_target = store.add_node(rust_proj, "target", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            rust_target,
            "debug.rlib",
            NodeFlags::empty(),
            500_000,
            503_808,
            NOW_SECS - 2 * DAY,
            0,
            0,
            0,
        );

        let maven_proj = store.add_node(root, "java-app", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            maven_proj,
            "pom.xml",
            NodeFlags::empty(),
            300,
            4096,
            NOW_SECS - 32 * DAY,
            0,
            0,
            0,
        );
        let maven_target = store.add_node(maven_proj, "target", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            maven_target,
            "classes.jar",
            NodeFlags::empty(),
            200_000,
            200_704,
            NOW_SECS - DAY,
            0,
            0,
            0,
        );

        let unmarked = store.add_node(root, "misc", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        let fake_target = store.add_node(unmarked, "target", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            fake_target,
            "data.bin",
            NodeFlags::empty(),
            900_000,
            901_120,
            NOW_SECS - 50 * DAY,
            0,
            0,
            0,
        );

        store.finalize_aggregation();

        let hits = find_dev_artifacts(&store, root, NOW_SECS, 30, false);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].project_name, "rust-app");
        assert_eq!(hits[0].kind, "target");
        assert_eq!(hits[0].stale_days, 35);
        assert_eq!(hits[1].project_name, "java-app");
        assert_eq!(hits[1].kind, "target");
        assert_eq!(hits[1].stale_days, 32);
    }

    #[test]
    fn detects_dotnet_bin_and_obj_with_csproj_and_fsproj() {
        let mut store = ScanStore::new(r"D:\DotNet", ScanMode::Win32);
        let root = store.root_id();

        let cs_proj = store.add_node(root, "MyService", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            cs_proj,
            "MyService.CSPROJ",
            NodeFlags::empty(),
            1200,
            4096,
            NOW_SECS - 45 * DAY,
            0,
            0,
            0,
        );
        let bin = store.add_node(cs_proj, "BIN", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            bin,
            "MyService.dll",
            NodeFlags::empty(),
            300_000,
            303_104,
            NOW_SECS - DAY,
            0,
            0,
            0,
        );
        let obj = store.add_node(cs_proj, "obj", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            obj,
            "project.assets.json",
            NodeFlags::empty(),
            100_000,
            102_400,
            NOW_SECS - DAY,
            0,
            0,
            0,
        );

        let fs_proj = store.add_node(root, "FsLib", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            fs_proj,
            "FsLib.fsproj",
            NodeFlags::empty(),
            800,
            4096,
            NOW_SECS - 20 * DAY,
            0,
            0,
            0,
        );
        let fs_bin = store.add_node(fs_proj, "bin", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            fs_bin,
            "FsLib.dll",
            NodeFlags::empty(),
            50_000,
            53_248,
            NOW_SECS - DAY,
            0,
            0,
            0,
        );

        let plain = store.add_node(root, "random-bin", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        let plain_bin = store.add_node(plain, "bin", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            plain_bin,
            "tool.exe",
            NodeFlags::empty(),
            1_000_000,
            1_003_520,
            NOW_SECS - 100 * DAY,
            0,
            0,
            0,
        );

        store.finalize_aggregation();

        let hits_30 = find_dev_artifacts(&store, root, NOW_SECS, 30, false);
        assert_eq!(hits_30.len(), 2);
        assert_eq!(hits_30[0].kind, "bin");
        assert_eq!(hits_30[0].logical_size, 300_000);
        assert_eq!(hits_30[1].kind, "obj");
        assert_eq!(hits_30[1].logical_size, 100_000);

        let hits_14 = find_dev_artifacts(&store, root, NOW_SECS, 14, false);
        assert_eq!(hits_14.len(), 3);
        assert_eq!(hits_14[2].project_name, "FsLib");
        assert_eq!(hits_14[2].kind, "bin");
    }

    #[test]
    fn detects_python_venv_caches_and_nested_pycache() {
        let mut store = ScanStore::new(r"D:\Py", ScanMode::Win32);
        let root = store.root_id();

        let py_proj = store.add_node(root, "ml-pipe", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            py_proj,
            "PYPROJECT.TOML",
            NodeFlags::empty(),
            500,
            4096,
            NOW_SECS - 50 * DAY,
            0,
            0,
            0,
        );
        let venv = store.add_node(py_proj, ".venv", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            venv,
            "site.py",
            NodeFlags::empty(),
            400_000,
            401_408,
            NOW_SECS - 2 * DAY,
            0,
            0,
            0,
        );
        let pytest_cache = store.add_node(py_proj, ".pytest_cache", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            pytest_cache,
            "README.md",
            NodeFlags::empty(),
            10_000,
            12_288,
            NOW_SECS - 2 * DAY,
            0,
            0,
            0,
        );
        let sub = store.add_node(py_proj, "pkg", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        let nested_sub = store.add_node(sub, "internal", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        let pycache = store.add_node(nested_sub, "__pycache__", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            pycache,
            "mod.cpython-312.pyc",
            NodeFlags::empty(),
            20_000,
            20_480,
            NOW_SECS - DAY,
            0,
            0,
            0,
        );

        let script_dir = store.add_node(root, "scripts", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            script_dir,
            "run.py",
            NodeFlags::empty(),
            200,
            4096,
            NOW_SECS - 35 * DAY,
            0,
            0,
            0,
        );
        let mypy = store.add_node(script_dir, ".mypy_cache", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            mypy,
            "cache.json",
            NodeFlags::empty(),
            5_000,
            8_192,
            NOW_SECS - DAY,
            0,
            0,
            0,
        );

        store.finalize_aggregation();

        let hits = find_dev_artifacts(&store, root, NOW_SECS, 30, false);
        let kinds: Vec<&str> = hits.iter().map(|h| h.kind.as_str()).collect();
        assert_eq!(kinds, vec![".venv", "__pycache__", ".pytest_cache", ".mypy_cache"]);
        assert_eq!(hits[1].project_name, "ml-pipe");
        assert_eq!(hits[1].stale_days, 50);
    }

    #[test]
    fn detects_web_and_gradle_markers_and_ignores_tombstones_in_source_activity() {
        let mut store = ScanStore::new(r"D:\Mixed", ScanMode::Win32);
        let root = store.root_id();

        let vite_app = store.add_node(root, "vite-ui", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            vite_app,
            "vite.config.ts",
            NodeFlags::empty(),
            300,
            4096,
            NOW_SECS - 40 * DAY,
            0,
            0,
            0,
        );
        let recent_deleted = store.add_node(
            vite_app,
            "temp.ts",
            NodeFlags::empty(),
            100,
            4096,
            NOW_SECS - DAY,
            0,
            0,
            0,
        );
        let dist = store.add_node(vite_app, "DIST", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            dist,
            "app.js",
            NodeFlags::empty(),
            80_000,
            81_920,
            NOW_SECS - DAY,
            0,
            0,
            0,
        );

        let android = store.add_node(root, "android", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            android,
            "settings.gradle.kts",
            NodeFlags::empty(),
            400,
            4096,
            NOW_SECS - 35 * DAY,
            0,
            0,
            0,
        );
        let g_build = store.add_node(android, "build", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            g_build,
            "app.apk",
            NodeFlags::empty(),
            120_000,
            122_880,
            NOW_SECS - DAY,
            0,
            0,
            0,
        );
        let dot_gradle = store.add_node(android, ".gradle", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            dot_gradle,
            "lock.bin",
            NodeFlags::empty(),
            30_000,
            32_768,
            NOW_SECS - DAY,
            0,
            0,
            0,
        );

        store.finalize_aggregation();
        store.tombstone_subtree(recent_deleted);

        let hits = find_dev_artifacts(&store, root, NOW_SECS, 30, false);
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].kind, "build");
        assert_eq!(hits[0].stale_days, 35);
        assert_eq!(hits[1].kind, "dist");
        assert_eq!(hits[1].stale_days, 40);
        assert_eq!(hits[2].kind, ".gradle");
    }

    #[test]
    fn collects_global_caches_from_store_and_disk_skipping_empty_or_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let disk_cache = tmp.path().join("npm-cache");
        std::fs::create_dir_all(&disk_cache).unwrap();
        std::fs::write(disk_cache.join("tarball.tgz"), vec![b'x'; 2048]).unwrap();

        let empty_cache = tmp.path().join("pip-cache");
        std::fs::create_dir_all(&empty_cache).unwrap();

        let missing_cache = tmp.path().join("missing-cache");

        // Create an in-store cache under a separate directory that matches store path
        let store_cache_dir = tmp.path().join("uv-cache");
        let mut store = ScanStore::new(tmp.path().to_string_lossy().as_ref(), ScanMode::Win32);
        let uv_node = store.add_node(
            store.root_id(),
            "uv-cache",
            NodeFlags::DIR,
            0,
            0,
            NOW_SECS - 10 * DAY,
            0,
            0,
            0,
        );
        store.add_node(
            uv_node,
            "wheel.whl",
            NodeFlags::empty(),
            4096,
            4096,
            NOW_SECS - 10 * DAY,
            0,
            0,
            0,
        );
        store.finalize_aggregation();

        let specs = vec![
            GlobalCacheSpec {
                kind: "npm-cache",
                display_name: "npm cache",
                path: disk_cache.to_string_lossy().to_string(),
            },
            GlobalCacheSpec {
                kind: "pip-cache",
                display_name: "pip cache",
                path: empty_cache.to_string_lossy().to_string(),
            },
            GlobalCacheSpec {
                kind: "missing-cache",
                display_name: "missing cache",
                path: missing_cache.to_string_lossy().to_string(),
            },
            GlobalCacheSpec {
                kind: "uv-cache",
                display_name: "uv cache",
                path: store_cache_dir.to_string_lossy().to_string(),
            },
        ];

        // High min_stale_days should still keep global caches visible
        let hits = find_dev_artifacts_with_caches(&store, store.root_id(), NOW_SECS, 9999, &specs);
        assert_eq!(hits.len(), 2);

        // Sorted descending by logical_size: uv-cache (4096) then npm-cache (2048)
        assert_eq!(hits[0].kind, "uv-cache");
        assert_eq!(hits[0].node_id, Some(uv_node.0));
        assert_eq!(hits[0].logical_size, 4096);
        assert_eq!(hits[0].stale_days, 10);
        assert!(hits[0].is_global_cache);

        assert_eq!(hits[1].kind, "npm-cache");
        assert_eq!(hits[1].node_id, None);
        assert_eq!(hits[1].logical_size, 2048);
        assert!(hits[1].allocated_size >= 2048);
        assert!(hits[1].is_global_cache);
    }

    #[test]
    fn works_in_combined_scan_mode_and_scoped_subdirectories() {
        let mut store = ScanStore::new("[Combined Scan]", ScanMode::Combined);
        let root = store.root_id();
        let proj = store.add_node(root, r"D:\ProjA", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            proj,
            "package.json",
            NodeFlags::empty(),
            100,
            4096,
            NOW_SECS - 40 * DAY,
            0,
            0,
            0,
        );
        let nm = store.add_node(proj, "node_modules", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.add_node(
            nm,
            "lib.js",
            NodeFlags::empty(),
            2048,
            4096,
            NOW_SECS - DAY,
            0,
            0,
            0,
        );
        store.finalize_aggregation();

        let hits = find_dev_artifacts(&store, root, NOW_SECS, 30, false);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].project_name, "ProjA");
        assert_eq!(hits[0].project_path, r"D:\ProjA");
        assert_eq!(hits[0].artifact_path, r"D:\ProjA\node_modules");

        // Also test find_dir_node_by_path in Combined mode
        assert_eq!(find_dir_node_by_path(&store, r"d:\proja\NODE_MODULES"), Some(nm));
    }

    #[test]
    fn find_dir_node_by_path_handles_posix_root_store() {
        let mut store = ScanStore::new("/", ScanMode::Apfs);
        let users = store.add_node(store.root_id(), "Users", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        let alice = store.add_node(users, "alice", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        let caches = store.add_node(alice, "Library", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        let pip = store.add_node(caches, "pip", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store.finalize_aggregation();

        assert_eq!(find_dir_node_by_path(&store, "/"), Some(store.root_id()));
        assert_eq!(find_dir_node_by_path(&store, "/Users/alice/Library/pip"), Some(pip));
        assert_eq!(find_dir_node_by_path(&store, r"C:\Users\alice"), None);
    }

    #[test]
    fn dev_artifact_dto_serializes_with_camel_case_keys() {
        let dto = DevArtifactDto {
            node_id: Some(42),
            project_name: "app".into(),
            project_path: r"D:\app".into(),
            artifact_path: r"D:\app\node_modules".into(),
            kind: "node_modules".into(),
            logical_size: 1024,
            allocated_size: 4096,
            last_source_activity_secs: 1000,
            stale_days: 30,
            is_global_cache: false,
        };
        let json = serde_json::to_string(&dto).unwrap();
        for key in [
            "\"nodeId\"",
            "\"projectName\"",
            "\"projectPath\"",
            "\"artifactPath\"",
            "\"kind\"",
            "\"logicalSize\"",
            "\"allocatedSize\"",
            "\"lastSourceActivitySecs\"",
            "\"staleDays\"",
            "\"isGlobalCache\"",
        ] {
            assert!(json.contains(key), "missing {key} in {json}");
        }
    }

    #[test]
    fn macos_global_cache_specs_covers_expected_developer_paths() {
        let specs = macos_global_cache_specs(Path::new("/Users/alice"));
        let by_kind: HashMap<&str, &str> = specs
            .iter()
            .map(|s| (s.kind, s.path.as_str()))
            .collect();

        let expected = [
            ("pip-cache", "/Users/alice/Library/Caches/pip"),
            ("uv-cache", "/Users/alice/Library/Caches/uv"),
            ("homebrew-cache", "/Users/alice/Library/Caches/Homebrew"),
            ("pnpm-store", "/Users/alice/Library/pnpm/store"),
            ("npm-cache", "/Users/alice/.npm/_cacache"),
            ("cargo-cache", "/Users/alice/.cargo/registry/cache"),
            ("gradle-caches", "/Users/alice/.gradle/caches"),
            ("nuget-packages", "/Users/alice/.nuget/packages"),
            (
                "xcode-derived-data",
                "/Users/alice/Library/Developer/Xcode/DerivedData",
            ),
        ];

        assert_eq!(specs.len(), expected.len());
        for (kind, path) in expected {
            assert_eq!(
                by_kind.get(kind).copied(),
                Some(path),
                "missing or mismatched macOS cache spec for {kind}"
            );
        }
    }
}
