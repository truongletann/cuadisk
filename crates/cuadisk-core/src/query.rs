use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::filter::{CompiledFilter, DateField, FilterSpec};
use crate::store::{ExtensionId, NodeFlags, NodeId, ScanStore};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SizeMode {
    #[default]
    Logical,
    Allocated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortColumn {
    Name,
    Path,
    Extension,
    #[default]
    Size,
    Allocated,
    Percent,
    Files,
    Folders,
    Modified,
    Created,
    Accessed,
    Attributes,
    Compression,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortDir {
    Asc,
    #[default]
    Desc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchPreset {
    Largest,
    Oldest,
    Temp,
    #[default]
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageResult<T> {
    pub items: Vec<T>,
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeRowDto {
    pub node_id: u32,
    pub parent_id: u32,
    pub name: String,
    pub path: String,
    pub extension: String,
    pub is_dir: bool,
    pub has_children: bool,
    pub logical_size: u64,
    pub allocated_size: u64,
    pub percent_of_parent: f32,
    pub file_count: u32,
    pub folder_count: u32,
    pub mtime_secs: i64,
    pub ctime_secs: i64,
    pub atime_secs: i64,
    pub attributes: String,
    pub flags: u16,
    pub compression_percent: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionBucketDto {
    pub extension: String,
    pub extension_group: String,
    pub logical_size: u64,
    pub allocated_size: u64,
    pub bytes: u64,
    pub file_count: u64,
    pub percent: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgeBucketDto {
    pub label: String,
    pub min_days: u32,
    pub max_days: Option<u32>,
    pub bytes: u64,
    pub file_count: u64,
    pub percent: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartSliceDto {
    pub node_id: Option<u32>,
    pub label: String,
    pub bytes: u64,
    pub file_count: u32,
    pub is_dir: bool,
    pub percent: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreemapRectDto {
    pub node_id: u32,
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub extension_group: String,
    pub bytes: u64,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub depth: u16,
}

const SECS_PER_DAY: i64 = 86_400;

const AGE_BUCKETS: [(&str, u32, Option<u32>); 8] = [
    ("<7d", 0, Some(7)),
    ("7-30d", 7, Some(30)),
    ("1-3m", 30, Some(90)),
    ("3-6m", 90, Some(180)),
    ("6-12m", 180, Some(365)),
    ("1-2y", 365, Some(730)),
    ("2-5y", 730, Some(1825)),
    (">5y", 1825, None),
];

const TEMP_SEARCH_PATTERNS: &[&str] = &[
    "*.tmp",
    "*.temp",
    "*.bak",
    "*.old",
    "*.dmp",
    "*.chk",
    "*.log",
    "~$*",
    "thumbs.db",
    "desktop.ini",
    "*/temp/*",
    "*/tmp/*",
    "*/cache/*",
];

fn classify_extension_lower(ext: &str) -> &'static str {
    match ext {
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "mpg" | "mpeg"
        | "m2ts" | "mts" | "3gp" | "ogv" => "video",
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" | "lz4" | "cab"
        | "arj" => "archive",
        "rs" | "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "py" | "pyw" | "go" | "java"
        | "kt" | "kts" | "cs" | "fs" | "cpp" | "cc" | "cxx" | "c" | "h" | "hpp" | "php"
        | "rb" | "swift" | "sql" | "json" | "jsonc" | "toml" | "yaml" | "yml" | "xml"
        | "html" | "htm" | "css" | "scss" | "sass" | "less" | "vue" | "svelte" | "sh"
        | "bash" | "zsh" | "ps1" | "psm1" | "bat" | "cmd" | "wasm" | "gradle" | "sln"
        | "csproj" | "lock" => "code",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "tif" | "tiff"
        | "heic" | "heif" | "avif" | "raw" | "cr2" | "nef" | "psd" | "ai" => "image",
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "opus" | "m4a" | "wma" | "aiff" | "alac"
        | "mid" | "midi" => "audio",
        "iso" | "img" | "vhd" | "vhdx" | "vmdk" | "vdi" | "qcow2" | "dmg" | "wim" | "esd" => {
            "disk_image"
        }
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp"
        | "rtf" | "txt" | "md" | "mdx" | "csv" | "tsv" | "epub" | "log" => "document",
        _ => "other",
    }
}

pub fn classify_extension(ext: &str) -> &'static str {
    let trimmed = ext.trim_start_matches('.');
    if trimmed.is_empty() {
        return "other";
    }
    if trimmed.bytes().all(|b| !b.is_ascii_uppercase()) {
        classify_extension_lower(trimmed)
    } else {
        classify_extension_lower(&trimmed.to_ascii_lowercase())
    }
}

pub fn classify_extension_with_overrides<'a>(
    ext: &str,
    overrides: Option<&'a HashMap<String, String>>,
) -> &'a str {
    let trimmed = ext.trim_start_matches('.');
    if trimmed.is_empty() {
        return "other";
    }
    if let Some(map) = overrides {
        let lower = if trimmed.bytes().all(|b| !b.is_ascii_uppercase()) {
            None
        } else {
            Some(trimmed.to_ascii_lowercase())
        };
        let key = lower.as_deref().unwrap_or(trimmed);
        if let Some(group) = map.get(key) {
            return group.as_str();
        }
        return classify_extension_lower(key);
    }
    classify_extension(trimmed)
}

#[inline]
fn is_valid_scope(store: &ScanStore, scope: NodeId) -> bool {
    scope.is_some() && scope.index() < store.len() && store.is_node_visible(scope)
}

#[inline]
fn pick_size(mode: SizeMode, logical: u64, allocated: u64) -> u64 {
    match mode {
        SizeMode::Logical => logical,
        SizeMode::Allocated => allocated,
    }
}

#[inline]
fn compression_percent(logical: u64, allocated: u64) -> f32 {
    if logical == 0 || allocated >= logical {
        0.0
    } else {
        ((1.0 - (allocated as f64 / logical as f64)) * 100.0) as f32
    }
}

#[inline]
fn percent_of(part: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        ((part as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
    }
}

fn format_attributes_buf(flags: NodeFlags) -> ([u8; 5], usize) {
    let mut buf = [0u8; 5];
    let mut len = 0;
    for (flag, ch) in [
        (NodeFlags::READONLY, b'R'),
        (NodeFlags::HIDDEN, b'H'),
        (NodeFlags::SYSTEM, b'S'),
        (NodeFlags::ARCHIVE, b'A'),
        (NodeFlags::COMPRESSED, b'C'),
    ] {
        if flags.contains(flag) {
            buf[len] = ch;
            len += 1;
        }
    }
    (buf, len)
}

fn format_attributes(flags: NodeFlags) -> String {
    let (buf, len) = format_attributes_buf(flags);
    std::str::from_utf8(&buf[..len])
        .expect("attribute bytes are ASCII")
        .to_owned()
}

fn cmp_ignore_case(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().flat_map(char::to_lowercase);
    let mut bi = b.chars().flat_map(char::to_lowercase);
    loop {
        match (ai.next(), bi.next()) {
            (Some(ca), Some(cb)) => {
                let ord = ca.cmp(&cb);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
        }
    }
}

struct SortEntry {
    id: NodeId,
    logical: u64,
    allocated: u64,
    files: u32,
}

fn sort_and_paginate(
    store: &ScanStore,
    mut entries: Vec<SortEntry>,
    parent_size: u64,
    sort: SortColumn,
    dir: SortDir,
    size_mode: SizeMode,
    offset: usize,
    limit: usize,
) -> PageResult<NodeRowDto> {
    entries.sort_by(|a, b| {
        let na = store.node(a.id);
        let nb = store.node(b.id);
        let ord = match sort {
            SortColumn::Name => cmp_ignore_case(store.name(a.id), store.name(b.id)),
            SortColumn::Path => cmp_ignore_case(&store.node_path(a.id), &store.node_path(b.id)),
            SortColumn::Extension => cmp_ignore_case(store.extension(a.id), store.extension(b.id)),
            SortColumn::Size | SortColumn::Percent => {
                pick_size(size_mode, a.logical, a.allocated)
                    .cmp(&pick_size(size_mode, b.logical, b.allocated))
            }
            SortColumn::Allocated => a.allocated.cmp(&b.allocated),
            SortColumn::Files => a.files.cmp(&b.files),
            SortColumn::Folders => na.folder_count.cmp(&nb.folder_count),
            SortColumn::Modified => na.mtime_secs.cmp(&nb.mtime_secs),
            SortColumn::Created => na.ctime_secs.cmp(&nb.ctime_secs),
            SortColumn::Accessed => na.atime_secs.cmp(&nb.atime_secs),
            SortColumn::Attributes => {
                let (ab, al) = format_attributes_buf(na.flags);
                let (bb, bl) = format_attributes_buf(nb.flags);
                ab[..al].cmp(&bb[..bl])
            }
            SortColumn::Compression => compression_percent(a.logical, a.allocated)
                .total_cmp(&compression_percent(b.logical, b.allocated)),
        };
        let directed = match dir {
            SortDir::Asc => ord,
            SortDir::Desc => ord.reverse(),
        };
        if directed != Ordering::Equal {
            directed
        } else {
            cmp_ignore_case(store.name(a.id), store.name(b.id)).then_with(|| a.id.0.cmp(&b.id.0))
        }
    });

    let total = entries.len();
    let start = offset.min(total);
    let end = start.saturating_add(limit).min(total);
    let items = entries[start..end]
        .iter()
        .map(|e| materialize_row(store, e, parent_size, size_mode))
        .collect();

    PageResult {
        items,
        total,
        offset,
        limit,
    }
}

fn materialize_row(
    store: &ScanStore,
    entry: &SortEntry,
    parent_size: u64,
    size_mode: SizeMode,
) -> NodeRowDto {
    let node = store.node(entry.id);
    let is_dir = node.is_dir();
    let has_children = is_dir && store.children_of(entry.id).any(|c| store.is_node_visible(c));
    let active_size = pick_size(size_mode, entry.logical, entry.allocated);
    NodeRowDto {
        node_id: entry.id.0,
        parent_id: node.parent.0,
        name: store.name(entry.id).to_owned(),
        path: store.node_path(entry.id),
        extension: store.extension(entry.id).to_owned(),
        is_dir,
        has_children,
        logical_size: entry.logical,
        allocated_size: entry.allocated,
        percent_of_parent: percent_of(active_size, parent_size),
        file_count: entry.files,
        folder_count: node.folder_count,
        mtime_secs: node.mtime_secs,
        ctime_secs: node.ctime_secs,
        atime_secs: node.atime_secs,
        attributes: format_attributes(node.flags),
        flags: node.flags.bits(),
        compression_percent: compression_percent(entry.logical, entry.allocated),
    }
}

fn empty_page(offset: usize, limit: usize) -> PageResult<NodeRowDto> {
    PageResult {
        items: Vec::new(),
        total: 0,
        offset,
        limit,
    }
}

fn visit_visible_descendants(store: &ScanStore, scope: NodeId, mut visit: impl FnMut(NodeId, u16)) {
    if !is_valid_scope(store, scope) {
        return;
    }
    let mut stack = Vec::new();
    for child in store.children_of(scope) {
        if store.is_node_visible(child) {
            stack.push((child, 1u16));
        }
    }
    while let Some((id, depth)) = stack.pop() {
        visit(id, depth);
        if store.node(id).is_dir() {
            let next_depth = depth.saturating_add(1);
            for child in store.children_of(id) {
                if store.is_node_visible(child) {
                    stack.push((child, next_depth));
                }
            }
        }
    }
}

fn parse_inline_query(inline_query: &str) -> FilterSpec {
    let mut include_globs = Vec::new();
    let mut exclude_globs = Vec::new();
    for token in inline_query.split(|c: char| c == ';' || c.is_whitespace()) {
        if token.is_empty() {
            continue;
        }
        if let Some(rest) = token.strip_prefix('-') {
            if !rest.is_empty() {
                exclude_globs.push(rest.to_owned());
            }
        } else {
            include_globs.push(token.to_owned());
        }
    }
    FilterSpec {
        include_globs,
        exclude_globs,
        files_only: true,
        ..Default::default()
    }
}

pub fn get_tree_children(
    store: &ScanStore,
    parent: NodeId,
    sort: SortColumn,
    dir: SortDir,
    size_mode: SizeMode,
    offset: usize,
    limit: usize,
) -> PageResult<NodeRowDto> {
    if !is_valid_scope(store, parent) {
        return empty_page(offset, limit);
    }
    let (pl, pa, _) = store.effective_sizes(parent);
    let parent_size = pick_size(size_mode, pl, pa);
    let mut entries = Vec::new();
    for child in store.children_of(parent) {
        if !store.is_node_visible(child) {
            continue;
        }
        let (logical, allocated, files) = store.effective_sizes(child);
        entries.push(SortEntry {
            id: child,
            logical,
            allocated,
            files,
        });
    }
    sort_and_paginate(store, entries, parent_size, sort, dir, size_mode, offset, limit)
}

#[allow(clippy::too_many_arguments)]
pub fn get_file_view(
    store: &ScanStore,
    scope: NodeId,
    inline_query: Option<&str>,
    sort: SortColumn,
    dir: SortDir,
    size_mode: SizeMode,
    offset: usize,
    limit: usize,
) -> PageResult<NodeRowDto> {
    if !is_valid_scope(store, scope) {
        return empty_page(offset, limit);
    }
    let compiled = match inline_query {
        Some(q) => {
            let spec = parse_inline_query(q);
            if spec.include_globs.is_empty() && spec.exclude_globs.is_empty() {
                None
            } else {
                match CompiledFilter::compile(&spec) {
                    Ok(c) => Some(c),
                    Err(_) => return empty_page(offset, limit),
                }
            }
        }
        None => None,
    };

    let (sl, sa, _) = store.effective_sizes(scope);
    let scope_size = pick_size(size_mode, sl, sa);
    let mut entries = Vec::new();
    visit_visible_descendants(store, scope, |id, _| {
        if store.node(id).is_dir() {
            return;
        }
        if let Some(filter) = &compiled {
            if !filter.matches_node(store, id) {
                return;
            }
        }
        let (logical, allocated, files) = store.effective_sizes(id);
        entries.push(SortEntry {
            id,
            logical,
            allocated,
            files,
        });
    });

    sort_and_paginate(store, entries, scope_size, sort, dir, size_mode, offset, limit)
}

pub fn get_extensions_summary(
    store: &ScanStore,
    scope: NodeId,
    size_mode: SizeMode,
) -> Vec<ExtensionBucketDto> {
    if !is_valid_scope(store, scope) {
        return Vec::new();
    }
    let mut buckets: HashMap<ExtensionId, (u64, u64, u64)> = HashMap::new();
    let mut total_bytes = 0u64;
    visit_visible_descendants(store, scope, |id, _| {
        let node = store.node(id);
        if node.is_dir() {
            return;
        }
        let (logical, allocated, _) = store.effective_sizes(id);
        let active = pick_size(size_mode, logical, allocated);
        total_bytes = total_bytes.saturating_add(active);
        let entry = buckets.entry(node.ext_id).or_insert((0, 0, 0));
        entry.0 = entry.0.saturating_add(logical);
        entry.1 = entry.1.saturating_add(allocated);
        entry.2 = entry.2.saturating_add(1);
    });

    let mut out: Vec<ExtensionBucketDto> = buckets
        .into_iter()
        .map(|(ext_id, (logical_size, allocated_size, file_count))| {
            let ext = store.extension_by_id(ext_id);
            let bytes = pick_size(size_mode, logical_size, allocated_size);
            ExtensionBucketDto {
                extension_group: classify_extension(ext).to_owned(),
                extension: ext.to_owned(),
                logical_size,
                allocated_size,
                bytes,
                file_count,
                percent: percent_of(bytes, total_bytes),
            }
        })
        .collect();

    out.sort_by(|a, b| {
        b.bytes
            .cmp(&a.bytes)
            .then_with(|| b.file_count.cmp(&a.file_count))
            .then_with(|| a.extension.cmp(&b.extension))
    });
    out
}

pub fn get_age_distribution(
    store: &ScanStore,
    scope: NodeId,
    date_field: DateField,
    size_mode: SizeMode,
    now_secs: i64,
) -> Vec<AgeBucketDto> {
    let mut bytes_acc = [0u64; 8];
    let mut count_acc = [0u64; 8];
    let mut total_bytes = 0u64;

    if is_valid_scope(store, scope) {
        visit_visible_descendants(store, scope, |id, _| {
            let node = store.node(id);
            if node.is_dir() {
                return;
            }
            let ts = match date_field {
                DateField::Modified => node.mtime_secs,
                DateField::Created => node.ctime_secs,
                DateField::Accessed => node.atime_secs,
            };
            let age_secs = now_secs.saturating_sub(ts).max(0);
            let idx = if age_secs < 7 * SECS_PER_DAY {
                0
            } else if age_secs < 30 * SECS_PER_DAY {
                1
            } else if age_secs < 90 * SECS_PER_DAY {
                2
            } else if age_secs < 180 * SECS_PER_DAY {
                3
            } else if age_secs < 365 * SECS_PER_DAY {
                4
            } else if age_secs < 730 * SECS_PER_DAY {
                5
            } else if age_secs < 1825 * SECS_PER_DAY {
                6
            } else {
                7
            };
            let (logical, allocated, _) = store.effective_sizes(id);
            let active = pick_size(size_mode, logical, allocated);
            bytes_acc[idx] = bytes_acc[idx].saturating_add(active);
            count_acc[idx] = count_acc[idx].saturating_add(1);
            total_bytes = total_bytes.saturating_add(active);
        });
    }

    AGE_BUCKETS
        .iter()
        .enumerate()
        .map(|(i, &(label, min_days, max_days))| AgeBucketDto {
            label: label.to_owned(),
            min_days,
            max_days,
            bytes: bytes_acc[i],
            file_count: count_acc[i],
            percent: percent_of(bytes_acc[i], total_bytes),
        })
        .collect()
}

pub fn compute_charts(
    store: &ScanStore,
    scope: NodeId,
    size_mode: SizeMode,
    top_n: usize,
) -> Vec<ChartSliceDto> {
    if top_n == 0 || !is_valid_scope(store, scope) {
        return Vec::new();
    }
    let mut children: Vec<(NodeId, u64, u32, bool)> = Vec::new();
    let mut total_bytes = 0u64;
    for child in store.children_of(scope) {
        if !store.is_node_visible(child) {
            continue;
        }
        let (logical, allocated, files) = store.effective_sizes(child);
        let bytes = pick_size(size_mode, logical, allocated);
        if bytes == 0 {
            continue;
        }
        total_bytes = total_bytes.saturating_add(bytes);
        children.push((child, bytes, files, store.node(child).is_dir()));
    }

    children.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| cmp_ignore_case(store.name(a.0), store.name(b.0)))
            .then_with(|| a.0 .0.cmp(&b.0 .0))
    });

    let mut slices = Vec::with_capacity(children.len().min(top_n.saturating_add(1)));
    for &(id, bytes, file_count, is_dir) in children.iter().take(top_n) {
        slices.push(ChartSliceDto {
            node_id: Some(id.0),
            label: store.name(id).to_owned(),
            bytes,
            file_count,
            is_dir,
            percent: percent_of(bytes, total_bytes),
        });
    }

    if children.len() > top_n {
        let mut rem_bytes = 0u64;
        let mut rem_files = 0u32;
        for &(_, bytes, file_count, _) in &children[top_n..] {
            rem_bytes = rem_bytes.saturating_add(bytes);
            rem_files = rem_files.saturating_add(file_count);
        }
        if rem_bytes > 0 {
            slices.push(ChartSliceDto {
                node_id: None,
                label: "Other".to_owned(),
                bytes: rem_bytes,
                file_count: rem_files,
                is_dir: false,
                percent: percent_of(rem_bytes, total_bytes),
            });
        }
    }
    slices
}

struct TreemapItem {
    id: NodeId,
    bytes: u64,
    depth: u16,
    area: f64,
}

#[inline]
fn worst_aspect_vals(r_max: f64, r_min: f64, sum: f64, side: f64) -> f64 {
    if sum <= 0.0 || side <= 0.0 || r_min <= 0.0 {
        return f64::INFINITY;
    }
    let s2 = sum * sum;
    let w2 = side * side;
    (w2 * r_max / s2).max(s2 / (w2 * r_min))
}

#[inline]
fn clamp_rect(x: f64, y: f64, w: f64, h: f64, max_w: f32, max_h: f32) -> (f32, f32, f32, f32) {
    let cx = (x as f32).clamp(0.0, max_w);
    let cy = (y as f32).clamp(0.0, max_h);
    let cw = (w as f32).max(0.0).min((max_w - cx).max(0.0));
    let ch = (h as f32).max(0.0).min((max_h - cy).max(0.0));
    (cx, cy, cw, ch)
}

#[allow(clippy::too_many_arguments)]
fn layout_treemap_row(
    store: &ScanStore,
    row: &[&TreemapItem],
    row_sum: f64,
    rx: &mut f64,
    ry: &mut f64,
    rw: &mut f64,
    rh: &mut f64,
    max_w: f32,
    max_h: f32,
    is_final: bool,
    out: &mut Vec<TreemapRectDto>,
) {
    if row.is_empty() || *rw <= 0.0 || *rh <= 0.0 || row_sum <= 0.0 {
        return;
    }
    if *rw >= *rh {
        let col_w = if is_final {
            *rw
        } else {
            (row_sum / *rh).min(*rw)
        };
        if col_w <= 0.0 {
            return;
        }
        let mut cy = *ry;
        let max_y = *ry + *rh;
        for (i, item) in row.iter().enumerate() {
            let ih = if i + 1 == row.len() {
                (max_y - cy).max(0.0)
            } else {
                (item.area / col_w).min(max_y - cy).max(0.0)
            };
            let (x, y, w, h) = clamp_rect(*rx, cy, col_w, ih, max_w, max_h);
            if w > 0.0 && h > 0.0 {
                let node = store.node(item.id);
                out.push(TreemapRectDto {
                    node_id: item.id.0,
                    name: store.name(item.id).to_owned(),
                    path: store.node_path(item.id),
                    is_dir: node.is_dir(),
                    extension_group: classify_extension(store.extension(item.id)).to_owned(),
                    bytes: item.bytes,
                    x,
                    y,
                    w,
                    h,
                    depth: item.depth,
                });
            }
            cy += ih;
        }
        *rx += col_w;
        *rw = (*rw - col_w).max(0.0);
    } else {
        let row_h = if is_final {
            *rh
        } else {
            (row_sum / *rw).min(*rh)
        };
        if row_h <= 0.0 {
            return;
        }
        let mut cx = *rx;
        let max_x = *rx + *rw;
        for (i, item) in row.iter().enumerate() {
            let iw = if i + 1 == row.len() {
                (max_x - cx).max(0.0)
            } else {
                (item.area / row_h).min(max_x - cx).max(0.0)
            };
            let (x, y, w, h) = clamp_rect(cx, *ry, iw, row_h, max_w, max_h);
            if w > 0.0 && h > 0.0 {
                let node = store.node(item.id);
                out.push(TreemapRectDto {
                    node_id: item.id.0,
                    name: store.name(item.id).to_owned(),
                    path: store.node_path(item.id),
                    is_dir: node.is_dir(),
                    extension_group: classify_extension(store.extension(item.id)).to_owned(),
                    bytes: item.bytes,
                    x,
                    y,
                    w,
                    h,
                    depth: item.depth,
                });
            }
            cx += iw;
        }
        *ry += row_h;
        *rh = (*rh - row_h).max(0.0);
    }
}

pub fn compute_treemap(
    store: &ScanStore,
    scope: NodeId,
    width: f32,
    height: f32,
    size_mode: SizeMode,
    max_rects: usize,
) -> Vec<TreemapRectDto> {
    if max_rects == 0
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
        || !is_valid_scope(store, scope)
    {
        return Vec::new();
    }

    let mut items = Vec::new();
    visit_visible_descendants(store, scope, |id, depth| {
        if store.node(id).is_dir() {
            return;
        }
        let (logical, allocated, _) = store.effective_sizes(id);
        let bytes = pick_size(size_mode, logical, allocated);
        if bytes > 0 {
            items.push(TreemapItem {
                id,
                bytes,
                depth,
                area: 0.0,
            });
        }
    });

    if items.is_empty() {
        return Vec::new();
    }

    if items.len() > max_rects {
        items.select_nth_unstable_by(max_rects, |a, b| {
            b.bytes.cmp(&a.bytes).then_with(|| a.id.0.cmp(&b.id.0))
        });
        items.truncate(max_rects);
    }
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.id.0.cmp(&b.id.0)));

    let total_bytes: u128 = items.iter().map(|i| i.bytes as u128).sum();
    if total_bytes == 0 {
        return Vec::new();
    }
    let width_f64 = width as f64;
    let height_f64 = height as f64;
    let total_area = width_f64 * height_f64;
    for item in &mut items {
        item.area = (item.bytes as f64 / total_bytes as f64) * total_area;
    }

    let mut out = Vec::with_capacity(items.len());
    let mut rx = 0.0f64;
    let mut ry = 0.0f64;
    let mut rw = width_f64;
    let mut rh = height_f64;
    let mut idx = 0usize;
    let mut row: Vec<&TreemapItem> = Vec::new();
    let mut row_sum = 0.0f64;

    while idx < items.len() && rw > 0.0 && rh > 0.0 {
        let item = &items[idx];
        let short_side = rw.min(rh);
        if short_side <= 0.0 {
            break;
        }
        if row.is_empty() {
            row.push(item);
            row_sum = item.area;
            idx += 1;
        } else {
            let cur_r_max = row[0].area;
            let cur_r_min = row[row.len() - 1].area;
            let cur_worst = worst_aspect_vals(cur_r_max, cur_r_min, row_sum, short_side);
            let next_sum = row_sum + item.area;
            let next_worst = worst_aspect_vals(
                cur_r_max.max(item.area),
                cur_r_min.min(item.area),
                next_sum,
                short_side,
            );
            if next_worst <= cur_worst {
                row.push(item);
                row_sum = next_sum;
                idx += 1;
            } else {
                layout_treemap_row(
                    store,
                    &row,
                    row_sum,
                    &mut rx,
                    &mut ry,
                    &mut rw,
                    &mut rh,
                    width,
                    height,
                    false,
                    &mut out,
                );
                row.clear();
                row_sum = 0.0;
            }
        }
    }

    if !row.is_empty() && rw > 0.0 && rh > 0.0 {
        layout_treemap_row(
            store,
            &row,
            row_sum,
            &mut rx,
            &mut ry,
            &mut rw,
            &mut rh,
            width,
            height,
            true,
            &mut out,
        );
    }

    out
}

#[allow(clippy::too_many_arguments)]
pub fn search_nodes(
    store: &ScanStore,
    scope: NodeId,
    spec: &FilterSpec,
    sort: SortColumn,
    dir: SortDir,
    size_mode: SizeMode,
    offset: usize,
    limit: usize,
) -> PageResult<NodeRowDto> {
    if !is_valid_scope(store, scope) {
        return empty_page(offset, limit);
    }
    let compiled = match CompiledFilter::compile(spec) {
        Ok(c) => c,
        Err(_) => return empty_page(offset, limit),
    };
    let (sl, sa, _) = store.effective_sizes(scope);
    let scope_size = pick_size(size_mode, sl, sa);
    let mut entries = Vec::new();
    visit_visible_descendants(store, scope, |id, _| {
        if !compiled.matches_search_node(store, id) {
            return;
        }
        let (logical, allocated, files) = store.effective_sizes(id);
        entries.push(SortEntry {
            id,
            logical,
            allocated,
            files,
        });
    });

    sort_and_paginate(store, entries, scope_size, sort, dir, size_mode, offset, limit)
}

#[allow(clippy::too_many_arguments)]
pub fn get_nodes_by_ids(
    store: &ScanStore,
    scope: NodeId,
    node_ids: &[NodeId],
    sort: SortColumn,
    dir: SortDir,
    size_mode: SizeMode,
    offset: usize,
    limit: usize,
) -> PageResult<NodeRowDto> {
    if !is_valid_scope(store, scope) {
        return empty_page(offset, limit);
    }
    let (sl, sa, _) = store.effective_sizes(scope);
    let scope_size = pick_size(size_mode, sl, sa);
    let mut seen = HashSet::with_capacity(node_ids.len());
    let mut entries = Vec::with_capacity(node_ids.len());

    for &id in node_ids {
        if id.is_none() || id.index() >= store.len() || !seen.insert(id) {
            continue;
        }
        if !store.is_node_visible(id) || store.node(id).is_tombstoned() {
            continue;
        }
        let (logical, allocated, files) = store.effective_sizes(id);
        entries.push(SortEntry {
            id,
            logical,
            allocated,
            files,
        });
    }

    sort_and_paginate(store, entries, scope_size, sort, dir, size_mode, offset, limit)
}

#[allow(clippy::too_many_arguments)]
pub fn search_nodes_with_preset(
    store: &ScanStore,
    scope: NodeId,
    preset: SearchPreset,
    spec: &FilterSpec,
    sort: SortColumn,
    dir: SortDir,
    size_mode: SizeMode,
    offset: usize,
    limit: usize,
) -> PageResult<NodeRowDto> {
    match preset {
        SearchPreset::Custom => search_nodes(store, scope, spec, sort, dir, size_mode, offset, limit),
        SearchPreset::Largest => {
            let mut resolved = spec.clone();
            if !resolved.folders_only {
                resolved.files_only = true;
            }
            search_nodes(
                store,
                scope,
                &resolved,
                SortColumn::Size,
                SortDir::Desc,
                size_mode,
                offset,
                limit,
            )
        }
        SearchPreset::Oldest => {
            let mut resolved = spec.clone();
            if !resolved.folders_only {
                resolved.files_only = true;
            }
            let date_sort = match resolved.date_field {
                DateField::Modified => SortColumn::Modified,
                DateField::Created => SortColumn::Created,
                DateField::Accessed => SortColumn::Accessed,
            };
            search_nodes(
                store,
                scope,
                &resolved,
                date_sort,
                SortDir::Asc,
                size_mode,
                offset,
                limit,
            )
        }
        SearchPreset::Temp => {
            let mut resolved = spec.clone();
            if !resolved.folders_only {
                resolved.files_only = true;
            }
            if resolved.include_globs.iter().all(|s| s.trim().is_empty()) {
                resolved.include_globs = TEMP_SEARCH_PATTERNS
                    .iter()
                    .map(|p| (*p).to_owned())
                    .collect();
            }
            search_nodes(store, scope, &resolved, sort, dir, size_mode, offset, limit)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{NodeFlags, ScanMode, ScanStore};

    const NOW: i64 = 1_800_000_000;
    const DAY: i64 = 86_400;

    fn build_sample_store() -> ScanStore {
        let mut store = ScanStore::new("D:\\root", ScanMode::Win32);
        let root = store.root_id();
        let media = store.add_node(root, "media", NodeFlags::DIR, 0, 0, NOW - 2 * DAY, NOW - 20 * DAY, NOW - 2 * DAY, 0);
        let docs = store.add_node(root, "docs", NodeFlags::DIR, 0, 0, NOW - 400 * DAY, NOW - 400 * DAY, NOW - 10 * DAY, 0);
        let code = store.add_node(root, "code", NodeFlags::DIR, 0, 0, NOW - 100 * DAY, NOW - 100 * DAY, NOW - 5 * DAY, 0);

        // Recent modified (2d ago), old created (40d ago) -> distinguishes Modified vs Created bucket 0
        store.add_node(
            media,
            "movie.mp4",
            NodeFlags::ARCHIVE | NodeFlags::READONLY,
            1_000,
            1_024,
            NOW - 2 * DAY,
            NOW - 40 * DAY,
            NOW - 1 * DAY,
            0,
        );
        // Compressed mkv: 2000 logical, 500 allocated => 75% compression
        store.add_node(
            media,
            "series.mkv",
            NodeFlags::COMPRESSED | NodeFlags::HIDDEN | NodeFlags::SYSTEM,
            2_000,
            500,
            NOW - 15 * DAY,
            NOW - 200 * DAY,
            NOW - 15 * DAY,
            0,
        );
        // Excluded by -*sample*
        store.add_node(
            media,
            "trailer_sample.mp4",
            NodeFlags::empty(),
            500,
            512,
            NOW - 120 * DAY,
            NOW - 120 * DAY,
            NOW - 120 * DAY,
            0,
        );
        // Old temp file
        store.add_node(
            docs,
            "old_cache.tmp",
            NodeFlags::HIDDEN,
            300,
            512,
            NOW - 2_000 * DAY,
            NOW - 2_000 * DAY,
            NOW - 1_000 * DAY,
            0,
        );
        // Code file
        store.add_node(
            code,
            "main.rs",
            NodeFlags::ARCHIVE,
            400,
            512,
            NOW - 500 * DAY,
            NOW - 900 * DAY,
            NOW - 3 * DAY,
            0,
        );

        store.finalize_aggregation();
        store
    }

    #[test]
    fn query_file_view_age_buckets_and_treemap_stay_within_bounds() {
        let store = build_sample_store(); // 5 files across extensions & ages
        let fv = get_file_view(
            &store,
            store.root_id(),
            Some("*.mp4;*.mkv -*sample*"),
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            50,
        );
        assert_eq!(fv.total, 2);
        assert!(fv.items[0].logical_size >= fv.items[1].logical_size);

        let ages_mod = get_age_distribution(
            &store,
            store.root_id(),
            DateField::Modified,
            SizeMode::Logical,
            NOW,
        );
        let ages_cre = get_age_distribution(
            &store,
            store.root_id(),
            DateField::Created,
            SizeMode::Logical,
            NOW,
        );
        assert_eq!(ages_mod.len(), 8);
        assert_ne!(ages_mod[0].bytes, ages_cre[0].bytes);
        let labels: Vec<&str> = ages_mod.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(
            labels,
            vec!["<7d", "7-30d", "1-3m", "3-6m", "6-12m", "1-2y", "2-5y", ">5y"]
        );

        let rects = compute_treemap(&store, store.root_id(), 800.0, 600.0, SizeMode::Logical, 200);
        assert!(!rects.is_empty());
        assert_eq!(rects.len(), 5);
        for r in &rects {
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= 800.5 && r.y + r.h <= 600.5);
            assert!(r.w > 0.0 && r.h > 0.0);
        }
    }

    #[test]
    fn get_tree_children_sorts_paginates_formats_attributes_and_compression() {
        let store = build_sample_store();
        let top = get_tree_children(
            &store,
            store.root_id(),
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            2,
        );
        assert_eq!(top.total, 3);
        assert_eq!(top.offset, 0);
        assert_eq!(top.limit, 2);
        assert_eq!(top.items.len(), 2);
        assert_eq!(top.items[0].name, "media");
        assert_eq!(top.items[0].logical_size, 3_500);
        assert!(top.items[0].has_children);
        assert!(top.items[0].is_dir);
        assert_eq!(top.items[1].name, "code");

        // Second page
        let page2 = get_tree_children(
            &store,
            store.root_id(),
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            2,
            2,
        );
        assert_eq!(page2.total, 3);
        assert_eq!(page2.items.len(), 1);
        assert_eq!(page2.items[0].name, "docs");

        let media_id = NodeId(top.items[0].node_id);
        let children = get_tree_children(
            &store,
            media_id,
            SortColumn::Allocated,
            SortDir::Desc,
            SizeMode::Allocated,
            0,
            10,
        );
        assert_eq!(children.items[0].name, "movie.mp4");
        assert_eq!(children.items[0].attributes, "RA");
        assert_eq!(
            children.items[0].flags,
            (NodeFlags::ARCHIVE | NodeFlags::READONLY).bits()
        );
        assert_eq!(children.items[0].compression_percent, 0.0);
        assert!(!children.items[0].has_children);

        let mkv = children.items.iter().find(|r| r.name == "series.mkv").unwrap();
        assert_eq!(mkv.attributes, "HSC");
        assert!((mkv.compression_percent - 75.0).abs() < 0.01);
        assert_eq!(mkv.path, "D:\\root\\media\\series.mkv");
        assert_eq!(mkv.extension, "mkv");

        // Check RHSAC ordering with all 5 bits
        let mut all_store = ScanStore::new("C:\\", ScanMode::Win32);
        all_store.add_node(
            all_store.root_id(),
            "all.bin",
            NodeFlags::READONLY
                | NodeFlags::HIDDEN
                | NodeFlags::SYSTEM
                | NodeFlags::ARCHIVE
                | NodeFlags::COMPRESSED,
            100,
            80,
            NOW,
            NOW,
            NOW,
            0,
        );
        all_store.finalize_aggregation();
        let all_rows = get_tree_children(
            &all_store,
            all_store.root_id(),
            SortColumn::Name,
            SortDir::Asc,
            SizeMode::Logical,
            0,
            10,
        );
        assert_eq!(all_rows.items[0].attributes, "RHSAC");
        assert!((all_rows.items[0].compression_percent - 20.0).abs() < 0.01);
    }

    #[test]
    fn get_extensions_summary_groups_sorts_and_computes_percents() {
        let store = build_sample_store();
        let exts = get_extensions_summary(&store, store.root_id(), SizeMode::Logical);
        // mkv (2000), mp4 (1500), rs (400), tmp (300)
        assert_eq!(exts.len(), 4);
        assert_eq!(exts[0].extension, "mkv");
        assert_eq!(exts[0].extension_group, "video");
        assert_eq!(exts[0].bytes, 2_000);
        assert_eq!(exts[0].file_count, 1);

        assert_eq!(exts[1].extension, "mp4");
        assert_eq!(exts[1].extension_group, "video");
        assert_eq!(exts[1].bytes, 1_500);
        assert_eq!(exts[1].file_count, 2);

        assert_eq!(exts[2].extension, "rs");
        assert_eq!(exts[2].extension_group, "code");

        assert_eq!(exts[3].extension, "tmp");
        assert_eq!(exts[3].extension_group, "other");

        let pct_sum: f32 = exts.iter().map(|e| e.percent).sum();
        assert!((pct_sum - 100.0).abs() < 0.05);

        // Allocated mode puts mp4 (1536) ahead of rs (512), tmp (512), mkv (500)
        let exts_alloc = get_extensions_summary(&store, store.root_id(), SizeMode::Allocated);
        assert_eq!(exts_alloc[0].extension, "mp4");
        assert_eq!(exts_alloc[0].bytes, 1_536);
        assert_eq!(exts_alloc[3].extension, "mkv");
        assert_eq!(exts_alloc[3].bytes, 500);
    }

    #[test]
    fn classify_extension_handles_groups_case_dots_and_overrides() {
        assert_eq!(classify_extension("MP4"), "video");
        assert_eq!(classify_extension(".zip"), "archive");
        assert_eq!(classify_extension("ts"), "code");
        assert_eq!(classify_extension("m2ts"), "video");
        assert_eq!(classify_extension("png"), "image");
        assert_eq!(classify_extension("flac"), "audio");
        assert_eq!(classify_extension("vhdx"), "disk_image");
        assert_eq!(classify_extension("pdf"), "document");
        assert_eq!(classify_extension("xyzunknown"), "other");
        assert_eq!(classify_extension(""), "other");

        let mut overrides = HashMap::new();
        overrides.insert("xyzunknown".into(), "code".into());
        assert_eq!(
            classify_extension_with_overrides(".XYZUNKNOWN", Some(&overrides)),
            "code"
        );
        assert_eq!(
            classify_extension_with_overrides("mp4", Some(&overrides)),
            "video"
        );
        assert_eq!(classify_extension_with_overrides("mp4", None), "video");
    }

    #[test]
    fn compute_charts_returns_top_n_plus_other_slice() {
        let store = build_sample_store();
        let slices = compute_charts(&store, store.root_id(), SizeMode::Logical, 2);
        // media (3500), code (400), Other (docs = 300)
        assert_eq!(slices.len(), 3);
        assert_eq!(slices[0].label, "media");
        assert_eq!(slices[0].bytes, 3_500);
        assert!(slices[0].node_id.is_some());
        assert!(slices[0].is_dir);
        assert_eq!(slices[1].label, "code");
        assert_eq!(slices[2].label, "Other");
        assert!(slices[2].node_id.is_none());
        assert_eq!(slices[2].bytes, 300);
        let pct_sum: f32 = slices.iter().map(|s| s.percent).sum();
        assert!((pct_sum - 100.0).abs() < 0.05);

        let all = compute_charts(&store, store.root_id(), SizeMode::Logical, 10);
        assert_eq!(all.len(), 3);
        assert!(all.iter().all(|s| s.node_id.is_some()));
    }

    #[test]
    fn search_nodes_and_presets_filter_and_sort_correctly() {
        let store = build_sample_store();

        let largest = search_nodes_with_preset(
            &store,
            store.root_id(),
            SearchPreset::Largest,
            &FilterSpec::default(),
            SortColumn::Name,
            SortDir::Asc,
            SizeMode::Logical,
            0,
            2,
        );
        assert_eq!(largest.total, 5);
        assert_eq!(largest.items[0].name, "series.mkv");
        assert_eq!(largest.items[1].name, "movie.mp4");

        let oldest = search_nodes_with_preset(
            &store,
            store.root_id(),
            SearchPreset::Oldest,
            &FilterSpec::default(),
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            2,
        );
        assert_eq!(oldest.total, 5);
        assert_eq!(oldest.items[0].name, "old_cache.tmp");
        assert_eq!(oldest.items[1].name, "main.rs");

        let temp = search_nodes_with_preset(
            &store,
            store.root_id(),
            SearchPreset::Temp,
            &FilterSpec::default(),
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            10,
        );
        assert_eq!(temp.total, 1);
        assert_eq!(temp.items[0].name, "old_cache.tmp");

        let custom = search_nodes(
            &store,
            store.root_id(),
            &FilterSpec {
                include_globs: vec!["*.mp4".into()],
                min_size: Some(600),
                ..Default::default()
            },
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            10,
        );
        assert_eq!(custom.total, 1);
        assert_eq!(custom.items[0].name, "movie.mp4");

        let folders = search_nodes(
            &store,
            store.root_id(),
            &FilterSpec {
                folders_only: true,
                include_globs: vec!["med*".into()],
                ..Default::default()
            },
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            10,
        );
        assert_eq!(folders.total, 1);
        assert_eq!(folders.items[0].name, "media");
        assert!(folders.items[0].is_dir);
    }

    #[test]
    fn search_nodes_custom_matches_both_files_and_directories_with_effective_sizes() {
        let mut store = build_sample_store();
        let both = search_nodes(
            &store,
            store.root_id(),
            &FilterSpec {
                include_globs: vec!["m*".into()],
                files_only: false,
                folders_only: false,
                ..Default::default()
            },
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            10,
        );
        // Matches dir "media" (3500), file "movie.mp4" (1000), and file "main.rs" (400)
        assert_eq!(both.total, 3);
        let names_and_dirs: Vec<(&str, bool)> = both
            .items
            .iter()
            .map(|r| (r.name.as_str(), r.is_dir))
            .collect();
        assert_eq!(
            names_and_dirs,
            vec![("media", true), ("movie.mp4", false), ("main.rs", false)]
        );

        // Under an active FilterOverlay, directory size predicates use effective_sizes(id).0.
        // Without filter, media is 3500 (> 2000). Filtered to *.mp4, media is 1500 (< 2000).
        let unfiltered_large = search_nodes(
            &store,
            store.root_id(),
            &FilterSpec {
                include_globs: vec!["m*".into()],
                min_size: Some(2_000),
                ..Default::default()
            },
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            10,
        );
        assert_eq!(unfiltered_large.total, 1);
        assert_eq!(unfiltered_large.items[0].name, "media");

        store
            .apply_filter(FilterSpec {
                include_globs: vec!["*.mp4".into()],
                ..Default::default()
            })
            .unwrap();
        let filtered_large = search_nodes(
            &store,
            store.root_id(),
            &FilterSpec {
                include_globs: vec!["m*".into()],
                min_size: Some(2_000),
                ..Default::default()
            },
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            10,
        );
        assert_eq!(filtered_large.total, 0);

        let filtered_both = search_nodes(
            &store,
            store.root_id(),
            &FilterSpec {
                include_globs: vec!["m*".into()],
                min_size: Some(1_000),
                ..Default::default()
            },
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            10,
        );
        let filtered_names: Vec<(&str, bool)> = filtered_both
            .items
            .iter()
            .map(|r| (r.name.as_str(), r.is_dir))
            .collect();
        assert_eq!(filtered_names, vec![("media", true), ("movie.mp4", false)]);
    }

    #[test]
    fn queries_respect_active_filter_overlay() {
        let mut store = build_sample_store();
        store
            .apply_filter(FilterSpec {
                include_globs: vec!["*.mp4".into()],
                ..Default::default()
            })
            .unwrap();

        let tree = get_tree_children(
            &store,
            store.root_id(),
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            10,
        );
        assert_eq!(tree.total, 1);
        assert_eq!(tree.items[0].name, "media");
        assert_eq!(tree.items[0].logical_size, 1_500);

        let fv = get_file_view(
            &store,
            store.root_id(),
            None,
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            10,
        );
        assert_eq!(fv.total, 2);

        let exts = get_extensions_summary(&store, store.root_id(), SizeMode::Logical);
        assert_eq!(exts.len(), 1);
        assert_eq!(exts[0].extension, "mp4");
        assert_eq!(exts[0].bytes, 1_500);

        let ages = get_age_distribution(
            &store,
            store.root_id(),
            DateField::Modified,
            SizeMode::Logical,
            NOW,
        );
        let total_age_bytes: u64 = ages.iter().map(|b| b.bytes).sum();
        assert_eq!(total_age_bytes, 1_500);

        let charts = compute_charts(&store, store.root_id(), SizeMode::Logical, 5);
        assert_eq!(charts.len(), 1);
        assert_eq!(charts[0].bytes, 1_500);

        let rects = compute_treemap(&store, store.root_id(), 400.0, 300.0, SizeMode::Logical, 10);
        assert_eq!(rects.len(), 2);

        let search = search_nodes(
            &store,
            store.root_id(),
            &FilterSpec {
                include_globs: vec!["*.mkv".into()],
                ..Default::default()
            },
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            10,
        );
        assert_eq!(search.total, 0);
    }

    #[test]
    fn get_file_view_inline_query_handles_spaces_semicolons_excludes_and_invalid_globs() {
        let store = build_sample_store();
        let fv = get_file_view(
            &store,
            store.root_id(),
            Some("*.mp4 *.rs -movie*"),
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            50,
        );
        let names: Vec<&str> = fv.items.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["trailer_sample.mp4", "main.rs"]);

        let excl_only = get_file_view(
            &store,
            store.root_id(),
            Some("-*.mp4;-*.mkv"),
            SortColumn::Name,
            SortDir::Asc,
            SizeMode::Logical,
            0,
            50,
        );
        let excl_names: Vec<&str> = excl_only.items.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(excl_names, vec!["main.rs", "old_cache.tmp"]);

        let bad = get_file_view(
            &store,
            store.root_id(),
            Some("[unclosed"),
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            50,
        );
        assert_eq!(bad.total, 0);
        assert!(bad.items.is_empty());
    }

    #[test]
    fn compute_treemap_handles_edge_cases_and_never_exceeds_bounds() {
        let store = build_sample_store();
        assert!(compute_treemap(&store, store.root_id(), 0.0, 600.0, SizeMode::Logical, 10).is_empty());
        assert!(compute_treemap(&store, store.root_id(), 800.0, 0.0, SizeMode::Logical, 10).is_empty());
        assert!(compute_treemap(&store, store.root_id(), 800.0, 600.0, SizeMode::Logical, 0).is_empty());
        assert!(compute_treemap(&store, store.root_id(), f32::NAN, 600.0, SizeMode::Logical, 10).is_empty());
        assert!(compute_treemap(&store, NodeId::NONE, 800.0, 600.0, SizeMode::Logical, 10).is_empty());

        let capped = compute_treemap(&store, store.root_id(), 800.0, 600.0, SizeMode::Logical, 2);
        assert_eq!(capped.len(), 2);
        let area_sum: f64 = capped.iter().map(|r| r.w as f64 * r.h as f64).sum();
        assert!((area_sum - 800.0 * 600.0).abs() < 1.0);
        for r in &capped {
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= 800.0 + 1e-3 && r.y + r.h <= 600.0 + 1e-3);
        }
    }

    #[test]
    fn dtos_and_enums_serialize_with_camel_case_keys() {
        assert_eq!(serde_json::to_string(&SizeMode::Allocated).unwrap(), "\"allocated\"");
        assert_eq!(serde_json::to_string(&SortColumn::Compression).unwrap(), "\"compression\"");
        assert_eq!(serde_json::to_string(&SortDir::Asc).unwrap(), "\"asc\"");
        assert_eq!(serde_json::to_string(&SearchPreset::Largest).unwrap(), "\"largest\"");

        let row = NodeRowDto {
            node_id: 1,
            parent_id: 0,
            name: "a.mp4".into(),
            path: "D:\\a.mp4".into(),
            extension: "mp4".into(),
            is_dir: false,
            has_children: false,
            logical_size: 100,
            allocated_size: 64,
            percent_of_parent: 50.0,
            file_count: 1,
            folder_count: 0,
            mtime_secs: 1,
            ctime_secs: 2,
            atime_secs: 3,
            attributes: "RA".into(),
            flags: 96,
            compression_percent: 36.0,
        };
        let row_json = serde_json::to_string(&row).unwrap();
        for key in [
            "nodeId",
            "parentId",
            "isDir",
            "hasChildren",
            "logicalSize",
            "allocatedSize",
            "percentOfParent",
            "fileCount",
            "folderCount",
            "mtimeSecs",
            "ctimeSecs",
            "atimeSecs",
            "attributes",
            "flags",
            "compressionPercent",
        ] {
            assert!(row_json.contains(&format!("\"{key}\"")), "missing {key}");
        }

        let ext_json = serde_json::to_string(&ExtensionBucketDto {
            extension: "mp4".into(),
            extension_group: "video".into(),
            logical_size: 100,
            allocated_size: 64,
            bytes: 100,
            file_count: 1,
            percent: 100.0,
        })
        .unwrap();
        assert!(ext_json.contains("\"extensionGroup\""));
        assert!(ext_json.contains("\"fileCount\""));

        let age_json = serde_json::to_string(&AgeBucketDto {
            label: "<7d".into(),
            min_days: 0,
            max_days: Some(7),
            bytes: 100,
            file_count: 1,
            percent: 100.0,
        })
        .unwrap();
        assert!(age_json.contains("\"minDays\""));
        assert!(age_json.contains("\"maxDays\""));

        let slice_json = serde_json::to_string(&ChartSliceDto {
            node_id: Some(1),
            label: "media".into(),
            bytes: 100,
            file_count: 1,
            is_dir: true,
            percent: 100.0,
        })
        .unwrap();
        assert!(slice_json.contains("\"nodeId\""));
        assert!(slice_json.contains("\"isDir\""));

        let rect_json = serde_json::to_string(&TreemapRectDto {
            node_id: 1,
            name: "a.mp4".into(),
            path: "D:\\a.mp4".into(),
            is_dir: false,
            extension_group: "video".into(),
            bytes: 100,
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 20.0,
            depth: 1,
        })
        .unwrap();
        assert!(rect_json.contains("\"nodeId\""));
        assert!(rect_json.contains("\"extensionGroup\""));
    }

    #[test]
    fn get_nodes_by_ids_dedupes_skips_tombstoned_and_sorts() {
        let mut store = ScanStore::new("D:\\Data", crate::store::ScanMode::Win32);
        let root = store.root_id();
        let a = store.add_node(root, "a.bin", NodeFlags::empty(), 100, 128, 10, 10, 10, 1);
        let b = store.add_node(root, "b.bin", NodeFlags::empty(), 500, 512, 20, 20, 20, 2);
        let c = store.add_node(root, "c.bin", NodeFlags::empty(), 300, 384, 30, 30, 30, 3);
        store.finalize_aggregation();
        store.tombstone_subtree(c);

        let page = get_nodes_by_ids(
            &store,
            root,
            &[a, b, a, c, NodeId(9999)],
            SortColumn::Size,
            SortDir::Desc,
            SizeMode::Logical,
            0,
            10,
        );
        assert_eq!(page.total, 2);
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].name, "b.bin");
        assert_eq!(page.items[1].name, "a.bin");
    }
}
