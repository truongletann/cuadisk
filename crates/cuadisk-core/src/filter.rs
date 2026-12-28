use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use rayon::prelude::*;
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use crate::store::{NodeFlags, NodeId, ScanStore};
use crate::{CoreError, CoreResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DateField {
    #[default]
    Modified,
    Created,
    Accessed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterSpec {
    #[serde(default)]
    pub include_globs: Vec<String>,
    #[serde(default)]
    pub exclude_globs: Vec<String>,
    #[serde(default)]
    pub regex: Option<String>,
    #[serde(default)]
    pub min_size: Option<u64>,
    #[serde(default)]
    pub max_size: Option<u64>,
    #[serde(default)]
    pub date_field: DateField,
    #[serde(default)]
    pub min_date_secs: Option<i64>,
    #[serde(default)]
    pub max_date_secs: Option<i64>,
    #[serde(default)]
    pub required_flags: NodeFlags,
    #[serde(default)]
    pub excluded_flags: NodeFlags,
    #[serde(default)]
    pub files_only: bool,
    #[serde(default)]
    pub folders_only: bool,
}

impl FilterSpec {
    pub fn is_empty(&self) -> bool {
        self.include_globs.iter().all(|s| s.trim().is_empty())
            && self.exclude_globs.iter().all(|s| s.trim().is_empty())
            && self.regex.as_deref().is_none_or(str::is_empty)
            && self.min_size.is_none()
            && self.max_size.is_none()
            && self.min_date_secs.is_none()
            && self.max_date_secs.is_none()
            && self.required_flags.is_empty()
            && self.excluded_flags.is_empty()
            && !self.files_only
            && !self.folders_only
    }
}

pub(crate) struct CompiledFilter {
    include_name: Option<GlobSet>,
    include_path: Option<GlobSet>,
    exclude_name: Option<GlobSet>,
    exclude_path: Option<GlobSet>,
    regex: Option<Regex>,
    min_size: Option<u64>,
    max_size: Option<u64>,
    date_field: DateField,
    min_date_secs: Option<i64>,
    max_date_secs: Option<i64>,
    required_flags: NodeFlags,
    excluded_flags: NodeFlags,
    files_only: bool,
    folders_only: bool,
}

fn build_glob_set(patterns: &[String]) -> CoreResult<Option<GlobSet>> {
    if patterns.is_empty() {
        return Ok(None);
    }
    let mut builder = GlobSetBuilder::new();
    for pat in patterns {
        let glob = GlobBuilder::new(pat)
            .case_insensitive(true)
            .literal_separator(false)
            .build()
            .map_err(|e| CoreError::InvalidInput(format!("invalid filter glob '{pat}': {e}")))?;
        builder.add(glob);
    }
    builder
        .build()
        .map(Some)
        .map_err(|e| CoreError::InvalidInput(format!("failed to compile filter globs: {e}")))
}

impl CompiledFilter {
    pub(crate) fn compile(spec: &FilterSpec) -> CoreResult<Self> {
        if spec.files_only && spec.folders_only {
            return Err(CoreError::InvalidInput(
                "cannot enable both filesOnly and foldersOnly".into(),
            ));
        }

        let mut include_name_pats = Vec::new();
        let mut include_path_pats = Vec::new();
        let mut exclude_name_pats = Vec::new();
        let mut exclude_path_pats = Vec::new();

        for raw in &spec.include_globs {
            for token in raw.split(';') {
                let token = token.trim();
                if token.is_empty() {
                    continue;
                }
                if let Some(rest) = token.strip_prefix('-') {
                    let pat = rest.trim();
                    if !pat.is_empty() {
                        push_glob_pattern(pat, &mut exclude_name_pats, &mut exclude_path_pats);
                    }
                } else {
                    push_glob_pattern(token, &mut include_name_pats, &mut include_path_pats);
                }
            }
        }

        for raw in &spec.exclude_globs {
            for token in raw.split(';') {
                let token = token.trim();
                if token.is_empty() {
                    continue;
                }
                let pat = token.strip_prefix('-').map(str::trim).unwrap_or(token);
                if !pat.is_empty() {
                    push_glob_pattern(pat, &mut exclude_name_pats, &mut exclude_path_pats);
                }
            }
        }

        let regex = match spec.regex.as_deref() {
            Some(pat) if !pat.is_empty() => Some(
                RegexBuilder::new(pat)
                    .case_insensitive(true)
                    .build()
                    .map_err(|e| CoreError::InvalidInput(format!("invalid filter regex: {e}")))?,
            ),
            _ => None,
        };

        Ok(Self {
            include_name: build_glob_set(&include_name_pats)?,
            include_path: build_glob_set(&include_path_pats)?,
            exclude_name: build_glob_set(&exclude_name_pats)?,
            exclude_path: build_glob_set(&exclude_path_pats)?,
            regex,
            min_size: spec.min_size,
            max_size: spec.max_size,
            date_field: spec.date_field,
            min_date_secs: spec.min_date_secs,
            max_date_secs: spec.max_date_secs,
            required_flags: spec.required_flags,
            excluded_flags: spec.excluded_flags,
            files_only: spec.files_only,
            folders_only: spec.folders_only,
        })
    }

    pub(crate) fn matches_node(&self, store: &ScanStore, id: NodeId) -> bool {
        let node = store.node(id);
        if node.is_tombstoned() || self.folders_only != node.is_dir() {
            return false;
        }
        self.matches_predicates(store, id, node.logical_size)
    }

    pub(crate) fn matches_search_node(&self, store: &ScanStore, id: NodeId) -> bool {
        let node = store.node(id);
        if node.is_tombstoned() {
            return false;
        }
        if self.files_only && node.is_dir() {
            return false;
        }
        if self.folders_only && !node.is_dir() {
            return false;
        }
        let logical_size = if node.is_dir() {
            store.effective_sizes(id).0
        } else {
            node.logical_size
        };
        self.matches_predicates(store, id, logical_size)
    }

    fn matches_predicates(&self, store: &ScanStore, id: NodeId, logical_size: u64) -> bool {
        let node = store.node(id);
        if !self.required_flags.is_empty() && !node.flags.contains(self.required_flags) {
            return false;
        }
        if !self.excluded_flags.is_empty() && node.flags.intersects(self.excluded_flags) {
            return false;
        }
        if let Some(min) = self.min_size {
            if logical_size < min {
                return false;
            }
        }
        if let Some(max) = self.max_size {
            if logical_size > max {
                return false;
            }
        }
        let ts = match self.date_field {
            DateField::Modified => node.mtime_secs,
            DateField::Created => node.ctime_secs,
            DateField::Accessed => node.atime_secs,
        };
        if let Some(min) = self.min_date_secs {
            if ts < min {
                return false;
            }
        }
        if let Some(max) = self.max_date_secs {
            if ts > max {
                return false;
            }
        }

        let name = store.name(id);
        if let Some(re) = &self.regex {
            if !re.is_match(name) {
                return false;
            }
        }

        let needs_path = self.include_path.is_some() || self.exclude_path.is_some();
        let norm_path = if needs_path {
            Some(store.node_path(id).replace('\\', "/"))
        } else {
            None
        };

        let has_include = self.include_name.is_some() || self.include_path.is_some();
        if has_include {
            let matched_name = self
                .include_name
                .as_ref()
                .is_some_and(|set| set.is_match(name));
            let matched_path = self
                .include_path
                .as_ref()
                .zip(norm_path.as_deref())
                .is_some_and(|(set, p)| set.is_match(p));
            if !matched_name && !matched_path {
                return false;
            }
        }

        if self
            .exclude_name
            .as_ref()
            .is_some_and(|set| set.is_match(name))
        {
            return false;
        }
        if self
            .exclude_path
            .as_ref()
            .zip(norm_path.as_deref())
            .is_some_and(|(set, p)| set.is_match(p))
        {
            return false;
        }

        true
    }
}

fn push_glob_pattern(pat: &str, name_pats: &mut Vec<String>, path_pats: &mut Vec<String>) {
    if pat.contains('\\') || pat.contains('/') {
        path_pats.push(pat.replace('\\', "/"));
    } else {
        name_pats.push(pat.to_owned());
    }
}

#[derive(Debug, Clone)]
pub struct FilterOverlay {
    matched: Vec<bool>,
    visible: Vec<bool>,
    logical: Vec<u64>,
    allocated: Vec<u64>,
    file_count: Vec<u32>,
    folders_only: bool,
}

impl FilterOverlay {
    pub fn compute(store: &ScanStore, spec: &FilterSpec) -> CoreResult<Self> {
        let compiled = CompiledFilter::compile(spec)?;
        let len = store.len();

        let matched: Vec<bool> = (0..len)
            .into_par_iter()
            .map(|idx| compiled.matches_node(store, NodeId(idx as u32)))
            .collect();

        let mut visible = vec![false; len];
        let mut logical = vec![0u64; len];
        let mut allocated = vec![0u64; len];
        let mut file_count = vec![0u32; len];

        let order = store.traversal_order();
        if compiled.folders_only {
            for id in order.into_iter().rev() {
                let idx = id.index();
                if store.node(id).is_dir() {
                    let has_visible_child = store.children_of(id).any(|c| visible[c.index()]);
                    visible[idx] = matched[idx] || has_visible_child;
                }
            }
        } else {
            for id in order.into_iter().rev() {
                let idx = id.index();
                let node = store.node(id);
                if node.is_dir() {
                    let mut sum_log = 0u64;
                    let mut sum_alloc = 0u64;
                    let mut sum_files = 0u32;
                    for child in store.children_of(id) {
                        let c_idx = child.index();
                        sum_log = sum_log.saturating_add(logical[c_idx]);
                        sum_alloc = sum_alloc.saturating_add(allocated[c_idx]);
                        sum_files = sum_files.saturating_add(file_count[c_idx]);
                    }
                    logical[idx] = sum_log;
                    allocated[idx] = sum_alloc;
                    file_count[idx] = sum_files;
                    visible[idx] = sum_files > 0;
                } else if matched[idx] {
                    logical[idx] = node.logical_size;
                    allocated[idx] = node.allocated_size;
                    file_count[idx] = 1;
                    visible[idx] = true;
                }
            }
        }

        Ok(Self {
            matched,
            visible,
            logical,
            allocated,
            file_count,
            folders_only: compiled.folders_only,
        })
    }

    #[inline]
    pub fn is_matched(&self, id: NodeId) -> bool {
        self.matched.get(id.index()).copied().unwrap_or(false)
    }

    #[inline]
    pub fn is_visible(&self, id: NodeId) -> bool {
        self.visible.get(id.index()).copied().unwrap_or(false)
    }

    #[inline]
    pub(crate) fn is_folders_only(&self) -> bool {
        self.folders_only
    }

    #[inline]
    pub(crate) fn sizes(&self, id: NodeId) -> (u64, u64, u32) {
        let idx = id.index();
        (
            self.logical.get(idx).copied().unwrap_or(0),
            self.allocated.get(idx).copied().unwrap_or(0),
            self.file_count.get(idx).copied().unwrap_or(0),
        )
    }

    #[inline]
    pub(crate) fn clear_node(&mut self, id: NodeId) {
        let idx = id.index();
        if idx < self.matched.len() {
            self.matched[idx] = false;
            self.visible[idx] = false;
            self.logical[idx] = 0;
            self.allocated[idx] = 0;
            self.file_count[idx] = 0;
        }
    }

    #[inline]
    pub(crate) fn subtract_ancestor(&mut self, id: NodeId, logical: u64, allocated: u64, files: u32) {
        let idx = id.index();
        if idx < self.logical.len() {
            self.logical[idx] = self.logical[idx].saturating_sub(logical);
            self.allocated[idx] = self.allocated[idx].saturating_sub(allocated);
            self.file_count[idx] = self.file_count[idx].saturating_sub(files);
            self.visible[idx] = self.file_count[idx] > 0;
        }
    }

    #[inline]
    pub(crate) fn set_dir_visibility(&mut self, id: NodeId, has_visible_child: bool) {
        let idx = id.index();
        if idx < self.visible.len() {
            self.visible[idx] = self.matched[idx] || has_visible_child;
        }
    }

    #[inline]
    pub(crate) fn zero_node_allocated(&mut self, id: NodeId) -> u64 {
        let idx = id.index();
        if idx < self.allocated.len() {
            let old = self.allocated[idx];
            self.allocated[idx] = 0;
            old
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{NodeFlags, ScanMode, ScanStore};

    fn build_filter_store() -> ScanStore {
        let mut store = ScanStore::new("D:\\root", ScanMode::Win32);
        let root = store.root_id();
        let media = store.add_node(root, "media", NodeFlags::DIR, 0, 0, 100, 100, 100, 0);
        let cache = store.add_node(
            root,
            "cache",
            NodeFlags::DIR | NodeFlags::HIDDEN,
            0,
            0,
            50,
            50,
            50,
            0,
        );
        store.add_node(media, "Clip.MP4", NodeFlags::ARCHIVE, 500, 512, 300, 100, 400, 0);
        store.add_node(media, "movie.mkv", NodeFlags::empty(), 1000, 1024, 200, 150, 250, 0);
        store.add_node(media, "scratch.tmp", NodeFlags::HIDDEN, 200, 256, 400, 100, 400, 0);
        store.add_node(
            cache,
            "thumb.mp4",
            NodeFlags::HIDDEN | NodeFlags::SYSTEM,
            80,
            128,
            350,
            200,
            350,
            0,
        );
        store.add_node(cache, "offline.mp4", NodeFlags::CLOUD_OFFLINE, 300, 0, 120, 120, 120, 0);
        store.finalize_aggregation();
        store
    }

    #[test]
    fn supports_semicolon_include_and_inline_exclude_globs_case_insensitively() {
        let mut store = build_filter_store();
        store
            .apply_filter(FilterSpec {
                include_globs: vec!["*.mp4;*.mkv;-thumb.mp4".into()],
                exclude_globs: vec!["*.TMP".into()],
                ..Default::default()
            })
            .unwrap();
        // Matches Clip.MP4 (500, 512), movie.mkv (1000, 1024), offline.mp4 (300, 0)
        assert_eq!(store.effective_sizes(store.root_id()), (1800, 1536, 3));
        assert!(store.active_filter().is_some());

        // Base nodes are untouched
        assert_eq!(store.node(store.root_id()).logical_size, 2080);
        assert_eq!(store.node(store.root_id()).file_count, 5);
    }

    #[test]
    fn supports_path_globs_with_separators() {
        let mut store = build_filter_store();
        store
            .apply_filter(FilterSpec {
                include_globs: vec!["*\\cache\\*.mp4".into()],
                ..Default::default()
            })
            .unwrap();
        assert_eq!(store.effective_sizes(store.root_id()), (380, 128, 2));
    }

    #[test]
    fn supports_regex_and_rejects_invalid_patterns() {
        let mut store = build_filter_store();
        store
            .apply_filter(FilterSpec {
                regex: Some("^clip|movie".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(store.effective_sizes(store.root_id()), (1500, 1536, 2));

        let bad_regex = store.apply_filter(FilterSpec {
            regex: Some("[unclosed".into()),
            ..Default::default()
        });
        assert!(matches!(bad_regex, Err(crate::CoreError::InvalidInput(_))));

        let bad_glob = store.apply_filter(FilterSpec {
            include_globs: vec!["[bad".into()],
            ..Default::default()
        });
        assert!(matches!(bad_glob, Err(crate::CoreError::InvalidInput(_))));

        let conflict = store.apply_filter(FilterSpec {
            files_only: true,
            folders_only: true,
            ..Default::default()
        });
        assert!(matches!(conflict, Err(crate::CoreError::InvalidInput(_))));
    }

    #[test]
    fn supports_size_date_and_flag_filters() {
        let mut store = build_filter_store();
        store
            .apply_filter(FilterSpec {
                min_size: Some(250),
                max_size: Some(600),
                ..Default::default()
            })
            .unwrap();
        // Clip.MP4 (500), offline.mp4 (300)
        assert_eq!(store.effective_sizes(store.root_id()), (800, 512, 2));

        store
            .apply_filter(FilterSpec {
                date_field: DateField::Created,
                min_date_secs: Some(150),
                max_date_secs: Some(250),
                ..Default::default()
            })
            .unwrap();
        // movie.mkv (ctime 150), thumb.mp4 (ctime 200)
        assert_eq!(store.effective_sizes(store.root_id()), (1080, 1152, 2));

        store
            .apply_filter(FilterSpec {
                date_field: DateField::Accessed,
                min_date_secs: Some(380),
                ..Default::default()
            })
            .unwrap();
        // Clip.MP4 (atime 400), scratch.tmp (atime 400)
        assert_eq!(store.effective_sizes(store.root_id()), (700, 768, 2));

        store
            .apply_filter(FilterSpec {
                required_flags: NodeFlags::HIDDEN,
                excluded_flags: NodeFlags::SYSTEM,
                ..Default::default()
            })
            .unwrap();
        // scratch.tmp only (thumb.mp4 excluded by SYSTEM)
        assert_eq!(store.effective_sizes(store.root_id()), (200, 256, 1));
    }

    #[test]
    fn folders_only_matches_directories_without_double_counting_and_updates_on_tombstone() {
        let mut store = ScanStore::new("D:\\root", ScanMode::Win32);
        let root = store.root_id();
        let outer = store.add_node(root, "target", NodeFlags::DIR, 0, 0, 10, 10, 10, 0);
        let inner = store.add_node(outer, "target", NodeFlags::DIR, 0, 0, 10, 10, 10, 0);
        store.add_node(inner, "out.bin", NodeFlags::empty(), 400, 512, 10, 10, 10, 0);
        let other = store.add_node(root, "src", NodeFlags::DIR, 0, 0, 10, 10, 10, 0);
        store.add_node(other, "main.rs", NodeFlags::empty(), 50, 64, 10, 10, 10, 0);
        store.finalize_aggregation();

        store
            .apply_filter(FilterSpec {
                include_globs: vec!["target".into()],
                folders_only: true,
                ..Default::default()
            })
            .unwrap();
        assert!(store.is_node_visible(outer));
        assert!(store.is_node_visible(inner));
        assert!(!store.is_node_visible(other));
        assert_eq!(store.effective_sizes(outer), (400, 512, 1));
        assert_eq!(store.effective_sizes(inner), (400, 512, 1));
        assert_eq!(store.effective_sizes(root), (0, 0, 0));

        store.tombstone_subtree(outer);
        assert!(!store.is_node_visible(outer));
        assert!(!store.is_node_visible(root));
        assert_eq!(store.node(root).logical_size, 50);
    }

    #[test]
    fn folders_only_effective_sizes_reflect_child_file_mutations() {
        let mut store = ScanStore::new("D:\\root", ScanMode::Win32);
        let root = store.root_id();
        let target = store.add_node(root, "target", NodeFlags::DIR, 0, 0, 10, 10, 10, 0);
        let a = store.add_node(target, "a.bin", NodeFlags::empty(), 300, 384, 10, 10, 10, 0);
        let b = store.add_node(target, "b.bin", NodeFlags::empty(), 100, 128, 10, 10, 10, 0);
        store.finalize_aggregation();

        store
            .apply_filter(FilterSpec {
                include_globs: vec!["target".into()],
                folders_only: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(store.effective_sizes(target), (400, 512, 2));

        store.mark_hardlink_deduped(a);
        assert_eq!(store.effective_sizes(target), (400, 128, 2));

        store.tombstone_subtree(b);
        assert_eq!(store.effective_sizes(target), (300, 0, 1));
    }

    #[test]
    fn files_only_excludes_empty_folders_and_keeps_matching_files() {
        let mut store = build_filter_store();
        let empty = store.add_node(store.root_id(), "empty_dir", NodeFlags::DIR, 0, 0, 10, 10, 10, 0);
        store.finalize_aggregation();
        store
            .apply_filter(FilterSpec {
                files_only: true,
                include_globs: vec!["*.mkv".into()],
                ..Default::default()
            })
            .unwrap();
        assert!(!store.is_node_visible(empty));
        assert_eq!(store.effective_sizes(store.root_id()), (1000, 1024, 1));
    }
}
