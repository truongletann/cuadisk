use std::collections::HashMap;

use bitflags::bitflags;
use serde::{Deserialize, Serialize};

use crate::filter::{FilterOverlay, FilterSpec};
use crate::CoreResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScanMode {
    NtfsMft,
    Win32,
    Combined,
    ImportedCsv,
    Ssh,
    Apfs,
    Posix,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(pub u32);

impl NodeId {
    pub const NONE: Self = Self(u32::MAX);

    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == u32::MAX
    }

    #[inline]
    pub const fn is_some(self) -> bool {
        self.0 != u32::MAX
    }

    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExtensionId(pub u16);

impl ExtensionId {
    pub const NONE: Self = Self(0);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameSpan {
    pub offset: u32,
    pub len: u16,
}

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
    pub struct NodeFlags: u16 {
        const DIR              = 1 << 0;
        const REPARSE          = 1 << 1;
        const SYMLINK          = 1 << 2;
        const HIDDEN           = 1 << 3;
        const SYSTEM           = 1 << 4;
        const READONLY         = 1 << 5;
        const ARCHIVE          = 1 << 6;
        const COMPRESSED       = 1 << 7;
        const SPARSE           = 1 << 8;
        const CLOUD_OFFLINE    = 1 << 9;
        const HARDLINK_DEDUPED = 1 << 10;
        const TOMBSTONED       = 1 << 11;
    }
}

#[derive(Debug, Clone)]
pub struct ExtensionTable {
    exts: Vec<String>,
    lookup: HashMap<String, ExtensionId>,
}

impl Default for ExtensionTable {
    fn default() -> Self {
        Self::new()
    }
}

impl ExtensionTable {
    pub fn new() -> Self {
        let mut lookup = HashMap::new();
        lookup.insert(String::new(), ExtensionId::NONE);
        Self {
            exts: vec![String::new()],
            lookup,
        }
    }

    pub fn intern(&mut self, ext: &str) -> ExtensionId {
        if ext.is_empty() {
            return ExtensionId::NONE;
        }
        let lower = if ext.is_ascii() && ext.bytes().all(|b| !b.is_ascii_uppercase()) {
            None
        } else {
            Some(ext.to_lowercase())
        };
        let key = lower.as_deref().unwrap_or(ext);
        if let Some(&id) = self.lookup.get(key) {
            return id;
        }
        let Ok(raw) = u16::try_from(self.exts.len()) else {
            return ExtensionId::NONE;
        };
        let id = ExtensionId(raw);
        let owned = lower.unwrap_or_else(|| ext.to_owned());
        self.lookup.insert(owned.clone(), id);
        self.exts.push(owned);
        id
    }

    #[inline]
    pub fn get(&self, id: ExtensionId) -> &str {
        self.exts
            .get(id.0 as usize)
            .map(String::as_str)
            .unwrap_or("")
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.exts.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.exts.is_empty()
    }
}

impl Serialize for ExtensionTable {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.exts.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ExtensionTable {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut exts = Vec::<String>::deserialize(deserializer)?;
        if exts.is_empty() {
            exts.push(String::new());
        }
        let mut lookup = HashMap::with_capacity(exts.len());
        for (i, ext) in exts.iter().enumerate() {
            if let Ok(raw) = u16::try_from(i) {
                lookup.insert(ext.clone(), ExtensionId(raw));
            }
        }
        Ok(Self { exts, lookup })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    pub parent: NodeId,
    pub first_child: NodeId,
    pub next_sibling: NodeId,
    pub name_span: NameSpan,
    pub ext_id: ExtensionId,
    pub flags: NodeFlags,
    pub frn: u64,
    pub logical_size: u64,
    pub allocated_size: u64,
    pub mtime_secs: i64,
    pub ctime_secs: i64,
    pub atime_secs: i64,
    pub file_count: u32,
    pub folder_count: u32,
    pub max_mtime_secs: i64,
}

impl Node {
    #[inline]
    pub fn is_dir(&self) -> bool {
        self.flags.contains(NodeFlags::DIR)
    }

    #[inline]
    pub fn is_tombstoned(&self) -> bool {
        self.flags.contains(NodeFlags::TOMBSTONED)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanStore {
    root_path: String,
    scan_mode: ScanMode,
    nodes: Vec<Node>,
    name_slab: String,
    extensions: ExtensionTable,
    #[serde(default)]
    access_denied_count: u64,
    #[serde(skip)]
    filter_spec: Option<FilterSpec>,
    #[serde(skip)]
    filter_overlay: Option<FilterOverlay>,
}

pub struct ChildrenIter<'a> {
    nodes: &'a [Node],
    next: NodeId,
}

impl<'a> Iterator for ChildrenIter<'a> {
    type Item = NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        while self.next.is_some() {
            let id = self.next;
            let node = self.nodes.get(id.index())?;
            self.next = node.next_sibling;
            if !node.is_tombstoned() {
                return Some(id);
            }
        }
        None
    }
}

fn extract_extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(pos) if pos > 0 && pos + 1 < name.len() => &name[pos + 1..],
        _ => "",
    }
}

impl ScanStore {
    pub fn new(root_path: impl Into<String>, scan_mode: ScanMode) -> Self {
        let root_path = root_path.into();
        let mut store = Self {
            root_path: root_path.clone(),
            scan_mode,
            nodes: Vec::new(),
            name_slab: String::new(),
            extensions: ExtensionTable::new(),
            access_denied_count: 0,
            filter_spec: None,
            filter_overlay: None,
        };
        let name_span = store.push_name(&root_path);
        store.nodes.push(Node {
            parent: NodeId::NONE,
            first_child: NodeId::NONE,
            next_sibling: NodeId::NONE,
            name_span,
            ext_id: ExtensionId::NONE,
            flags: NodeFlags::DIR,
            frn: 0,
            logical_size: 0,
            allocated_size: 0,
            mtime_secs: 0,
            ctime_secs: 0,
            atime_secs: 0,
            file_count: 0,
            folder_count: 0,
            max_mtime_secs: 0,
        });
        store
    }

    fn push_name(&mut self, name: &str) -> NameSpan {
        let offset = u32::try_from(self.name_slab.len())
            .expect("ScanStore name slab exceeded u32::MAX bytes");
        let truncated = if name.len() <= u16::MAX as usize {
            name
        } else {
            let mut end = u16::MAX as usize;
            while !name.is_char_boundary(end) {
                end -= 1;
            }
            &name[..end]
        };
        self.name_slab.push_str(truncated);
        NameSpan {
            offset,
            len: truncated.len() as u16,
        }
    }

    #[inline]
    pub fn root_id(&self) -> NodeId {
        NodeId(0)
    }

    #[inline]
    pub fn root_path(&self) -> &str {
        &self.root_path
    }

    #[inline]
    pub fn scan_mode(&self) -> ScanMode {
        self.scan_mode
    }

    #[inline]
    pub fn access_denied_count(&self) -> u64 {
        self.access_denied_count
    }

    #[inline]
    pub fn set_access_denied_count(&mut self, count: u64) {
        self.access_denied_count = count;
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    #[inline]
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    #[inline]
    pub fn node_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id.index()]
    }

    #[inline]
    pub fn name(&self, id: NodeId) -> &str {
        let span = self.nodes[id.index()].name_span;
        let start = span.offset as usize;
        let end = start + span.len as usize;
        &self.name_slab[start..end]
    }

    #[inline]
    pub fn extension(&self, id: NodeId) -> &str {
        self.extensions.get(self.nodes[id.index()].ext_id)
    }

    #[inline]
    pub(crate) fn extension_by_id(&self, id: ExtensionId) -> &str {
        self.extensions.get(id)
    }

    #[inline]
    pub fn children_of(&self, parent: NodeId) -> ChildrenIter<'_> {
        let next = if parent.is_some() {
            self.nodes
                .get(parent.index())
                .map(|n| n.first_child)
                .unwrap_or(NodeId::NONE)
        } else {
            NodeId::NONE
        };
        ChildrenIter {
            nodes: &self.nodes,
            next,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_node(
        &mut self,
        parent: NodeId,
        name: &str,
        flags: NodeFlags,
        logical_size: u64,
        allocated_size: u64,
        mtime_secs: i64,
        ctime_secs: i64,
        atime_secs: i64,
        frn: u64,
    ) -> NodeId {
        assert!(
            parent.is_some() && parent.index() < self.nodes.len(),
            "parent NodeId out of bounds: {parent:?}"
        );
        let id_raw =
            u32::try_from(self.nodes.len()).expect("ScanStore node arena exceeded u32::MAX nodes");
        let id = NodeId(id_raw);
        let name_span = self.push_name(name);
        let ext_id = if flags.contains(NodeFlags::DIR) {
            ExtensionId::NONE
        } else {
            self.extensions.intern(extract_extension(name))
        };
        let is_file = !flags.contains(NodeFlags::DIR);
        let next_sibling = self.nodes[parent.index()].first_child;
        self.nodes[parent.index()].first_child = id;
        self.nodes.push(Node {
            parent,
            first_child: NodeId::NONE,
            next_sibling,
            name_span,
            ext_id,
            flags,
            frn,
            logical_size,
            allocated_size: if flags.contains(NodeFlags::HARDLINK_DEDUPED) {
                0
            } else {
                allocated_size
            },
            mtime_secs,
            ctime_secs,
            atime_secs,
            file_count: u32::from(is_file && !flags.contains(NodeFlags::TOMBSTONED)),
            folder_count: 0,
            max_mtime_secs: mtime_secs,
        });
        id
    }

    pub fn node_path(&self, id: NodeId) -> String {
        if id.is_none() || id.index() >= self.nodes.len() {
            return String::new();
        }
        if id == self.root_id() {
            return self.root_path.clone();
        }
        let mut parts = Vec::new();
        let mut cur = id;
        while cur.is_some() && cur != self.root_id() {
            parts.push(self.name(cur));
            cur = self.nodes[cur.index()].parent;
        }
        parts.reverse();
        let (raw_base, base, rest) = if self.scan_mode == ScanMode::Combined {
            let Some((first, tail)) = parts.split_first() else {
                return self.root_path.clone();
            };
            if tail.is_empty() {
                return (*first).to_owned();
            }
            (*first, first.trim_end_matches(['\\', '/']), tail)
        } else {
            (
                self.root_path.as_str(),
                self.root_path.trim_end_matches(['\\', '/']),
                parts.as_slice(),
            )
        };
        let sep = if matches!(self.scan_mode, ScanMode::Ssh | ScanMode::Apfs | ScanMode::Posix)
            || raw_base.starts_with('/')
        {
            '/'
        } else {
            '\\'
        };
        let total_len = base.len() + rest.iter().map(|p| 1 + p.len()).sum::<usize>();
        let mut out = String::with_capacity(total_len);
        out.push_str(base);
        for part in rest {
            out.push(sep);
            out.push_str(part);
        }
        out
    }

    pub(crate) fn traversal_order(&self) -> Vec<NodeId> {
        let root = self.root_id();
        if self.nodes.is_empty() || self.nodes[root.index()].is_tombstoned() {
            return Vec::new();
        }
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            order.push(id);
            let mut child = self.nodes[id.index()].first_child;
            while child.is_some() {
                let cnode = &self.nodes[child.index()];
                if !cnode.is_tombstoned() {
                    stack.push(child);
                }
                child = cnode.next_sibling;
            }
        }
        order
    }

    pub fn finalize_aggregation(&mut self) {
        let order = self.traversal_order();
        for id in order.into_iter().rev() {
            let idx = id.index();
            if self.nodes[idx].is_dir() {
                let mut logical = 0u64;
                let mut allocated = 0u64;
                let mut files = 0u32;
                let mut folders = 0u32;
                let mut max_mtime = self.nodes[idx].mtime_secs;
                let mut child = self.nodes[idx].first_child;
                while child.is_some() {
                    let cnode = &self.nodes[child.index()];
                    if !cnode.is_tombstoned() {
                        logical = logical.saturating_add(cnode.logical_size);
                        allocated = allocated.saturating_add(cnode.allocated_size);
                        files = files.saturating_add(cnode.file_count);
                        folders = folders.saturating_add(cnode.folder_count);
                        if cnode.is_dir() {
                            folders = folders.saturating_add(1);
                        }
                        if cnode.max_mtime_secs > max_mtime {
                            max_mtime = cnode.max_mtime_secs;
                        }
                    }
                    child = cnode.next_sibling;
                }
                let node = &mut self.nodes[idx];
                node.logical_size = logical;
                node.allocated_size = allocated;
                node.file_count = files;
                node.folder_count = folders;
                node.max_mtime_secs = max_mtime;
            } else {
                let node = &mut self.nodes[idx];
                node.file_count = u32::from(!node.is_tombstoned());
                node.folder_count = 0;
                node.max_mtime_secs = node.mtime_secs;
                if node.flags.contains(NodeFlags::HARDLINK_DEDUPED) {
                    node.allocated_size = 0;
                }
            }
        }
        if let Some(spec) = self.filter_spec.clone() {
            if let Ok(overlay) = FilterOverlay::compute(self, &spec) {
                self.filter_overlay = Some(overlay);
            }
        }
    }

    pub fn tombstone_subtree(&mut self, id: NodeId) {
        if id.is_none() || id.index() >= self.nodes.len() {
            return;
        }
        if self.nodes[id.index()].is_tombstoned() {
            return;
        }

        let target = &self.nodes[id.index()];
        let parent_start = target.parent;
        let delta_logical = target.logical_size;
        let delta_allocated = target.allocated_size;
        let delta_files = target.file_count;
        let delta_folders = target
            .folder_count
            .saturating_add(u32::from(target.is_dir()));
        let removed_max_mtime = target.max_mtime_secs;
        let (overlay_logical, overlay_allocated, overlay_files) = self
            .filter_overlay
            .as_ref()
            .filter(|o| !o.is_folders_only())
            .map(|o| o.sizes(id))
            .unwrap_or((0, 0, 0));

        let mut stack = vec![id];
        while let Some(cur) = stack.pop() {
            let idx = cur.index();
            if self.nodes[idx].is_tombstoned() {
                continue;
            }
            let mut child = self.nodes[idx].first_child;
            while child.is_some() {
                let cnode = &self.nodes[child.index()];
                if !cnode.is_tombstoned() {
                    stack.push(child);
                }
                child = cnode.next_sibling;
            }
            let node = &mut self.nodes[idx];
            node.flags.insert(NodeFlags::TOMBSTONED);
            node.logical_size = 0;
            node.allocated_size = 0;
            node.file_count = 0;
            node.folder_count = 0;
            if let Some(overlay) = self.filter_overlay.as_mut() {
                overlay.clear_node(cur);
            }
        }

        let mut cur = parent_start;
        let mut recheck_mtime = true;
        while cur.is_some() {
            let p_idx = cur.index();
            let p_parent = self.nodes[p_idx].parent;
            let p_node = &mut self.nodes[p_idx];
            p_node.logical_size = p_node.logical_size.saturating_sub(delta_logical);
            p_node.allocated_size = p_node.allocated_size.saturating_sub(delta_allocated);
            p_node.file_count = p_node.file_count.saturating_sub(delta_files);
            p_node.folder_count = p_node.folder_count.saturating_sub(delta_folders);

            if recheck_mtime {
                if self.nodes[p_idx].max_mtime_secs == removed_max_mtime {
                    let mut max_mtime = self.nodes[p_idx].mtime_secs;
                    let mut child = self.nodes[p_idx].first_child;
                    while child.is_some() {
                        let cnode = &self.nodes[child.index()];
                        if !cnode.is_tombstoned() && cnode.max_mtime_secs > max_mtime {
                            max_mtime = cnode.max_mtime_secs;
                        }
                        child = cnode.next_sibling;
                    }
                    self.nodes[p_idx].max_mtime_secs = max_mtime;
                } else {
                    recheck_mtime = false;
                }
            }

            if let Some(overlay) = self.filter_overlay.as_mut() {
                if overlay.is_folders_only() {
                    let has_visible_child = {
                        let mut found = false;
                        let mut child = self.nodes[p_idx].first_child;
                        while child.is_some() {
                            let cnode = &self.nodes[child.index()];
                            if !cnode.is_tombstoned() && overlay.is_visible(child) {
                                found = true;
                                break;
                            }
                            child = cnode.next_sibling;
                        }
                        found
                    };
                    overlay.set_dir_visibility(cur, has_visible_child);
                } else {
                    overlay.subtract_ancestor(cur, overlay_logical, overlay_allocated, overlay_files);
                }
            }

            cur = p_parent;
        }
    }

    pub fn mark_hardlink_deduped(&mut self, id: NodeId) {
        if id.is_none() || id.index() >= self.nodes.len() {
            return;
        }
        let idx = id.index();
        if self.nodes[idx].flags.contains(NodeFlags::HARDLINK_DEDUPED)
            || self.nodes[idx].is_tombstoned()
            || self.nodes[idx].is_dir()
        {
            return;
        }
        let old_alloc = self.nodes[idx].allocated_size;
        let parent_start = self.nodes[idx].parent;
        self.nodes[idx].flags.insert(NodeFlags::HARDLINK_DEDUPED);
        self.nodes[idx].allocated_size = 0;

        let overlay_delta = self
            .filter_overlay
            .as_mut()
            .filter(|o| !o.is_folders_only())
            .map(|o| o.zero_node_allocated(id))
            .unwrap_or(0);

        if old_alloc == 0 && overlay_delta == 0 {
            return;
        }

        let mut cur = parent_start;
        while cur.is_some() {
            let p_idx = cur.index();
            self.nodes[p_idx].allocated_size =
                self.nodes[p_idx].allocated_size.saturating_sub(old_alloc);
            if overlay_delta > 0 {
                if let Some(overlay) = self.filter_overlay.as_mut() {
                    overlay.subtract_ancestor(cur, 0, overlay_delta, 0);
                }
            }
            cur = self.nodes[p_idx].parent;
        }
    }

    pub fn apply_filter(&mut self, spec: FilterSpec) -> CoreResult<()> {
        let overlay = FilterOverlay::compute(self, &spec)?;
        self.filter_spec = Some(spec);
        self.filter_overlay = Some(overlay);
        Ok(())
    }

    pub fn clear_filter(&mut self) {
        self.filter_spec = None;
        self.filter_overlay = None;
    }

    #[inline]
    pub fn active_filter(&self) -> Option<&FilterSpec> {
        self.filter_spec.as_ref()
    }

    #[inline]
    pub fn is_node_visible(&self, id: NodeId) -> bool {
        if id.is_none() || id.index() >= self.nodes.len() {
            return false;
        }
        if self.nodes[id.index()].is_tombstoned() {
            return false;
        }
        match &self.filter_overlay {
            Some(overlay) => overlay.is_visible(id),
            None => true,
        }
    }

    #[inline]
    pub fn effective_sizes(&self, id: NodeId) -> (u64, u64, u32) {
        if id.is_none() || id.index() >= self.nodes.len() {
            return (0, 0, 0);
        }
        let node = &self.nodes[id.index()];
        if node.is_tombstoned() {
            return (0, 0, 0);
        }
        match &self.filter_overlay {
            Some(overlay) if overlay.is_folders_only() => {
                if overlay.is_matched(id) {
                    (node.logical_size, node.allocated_size, node.file_count)
                } else {
                    (0, 0, 0)
                }
            }
            Some(overlay) => overlay.sizes(id),
            None => (node.logical_size, node.allocated_size, node.file_count),
        }
    }

    pub(crate) fn compact_copy(&self, min_file_logical_size: Option<u64>) -> ScanStore {
        let mut out = ScanStore::new(self.root_path.clone(), self.scan_mode);
        if self.nodes.is_empty() {
            return out;
        }
        let src_root = self.node(self.root_id());
        if src_root.is_tombstoned() {
            out.node_mut(out.root_id()).flags.insert(NodeFlags::TOMBSTONED);
            return out;
        }
        {
            let dst_root = out.node_mut(out.root_id());
            dst_root.flags = src_root.flags.difference(NodeFlags::TOMBSTONED) | NodeFlags::DIR;
            dst_root.frn = src_root.frn;
            dst_root.logical_size = src_root.logical_size;
            dst_root.allocated_size = src_root.allocated_size;
            dst_root.mtime_secs = src_root.mtime_secs;
            dst_root.ctime_secs = src_root.ctime_secs;
            dst_root.atime_secs = src_root.atime_secs;
            dst_root.file_count = src_root.file_count;
            dst_root.folder_count = src_root.folder_count;
            dst_root.max_mtime_secs = src_root.max_mtime_secs;
        }

        let mut stack = vec![(self.root_id(), out.root_id())];
        while let Some((src_parent, dst_parent)) = stack.pop() {
            let children: Vec<NodeId> = self.children_of(src_parent).collect();
            for &src_child in children.iter().rev() {
                let cnode = self.node(src_child);
                if !cnode.is_dir()
                    && min_file_logical_size.is_some_and(|min| cnode.logical_size < min)
                {
                    continue;
                }
                let flags = cnode.flags.difference(NodeFlags::TOMBSTONED);
                let dst_child = out.add_node(
                    dst_parent,
                    self.name(src_child),
                    flags,
                    cnode.logical_size,
                    cnode.allocated_size,
                    cnode.mtime_secs,
                    cnode.ctime_secs,
                    cnode.atime_secs,
                    cnode.frn,
                );
                {
                    let dst = out.node_mut(dst_child);
                    dst.logical_size = cnode.logical_size;
                    dst.allocated_size = cnode.allocated_size;
                    dst.file_count = cnode.file_count;
                    dst.folder_count = cnode.folder_count;
                    dst.max_mtime_secs = cnode.max_mtime_secs;
                }
                if cnode.is_dir() {
                    stack.push((src_child, dst_child));
                }
            }
        }
        out
    }

    pub(crate) fn validate_integrity(&self) -> CoreResult<()> {
        if self.nodes.is_empty() {
            return Err(crate::CoreError::InvalidInput(
                "corrupt snapshot: missing root node".into(),
            ));
        }
        if self.nodes[0].parent.is_some() {
            return Err(crate::CoreError::InvalidInput(
                "corrupt snapshot: root node must not have a parent".into(),
            ));
        }
        if !self.nodes[0].is_dir() {
            return Err(crate::CoreError::InvalidInput(
                "corrupt snapshot: root node must be a directory".into(),
            ));
        }
        let n = self.nodes.len();
        for (idx, node) in self.nodes.iter().enumerate() {
            let start = node.name_span.offset as usize;
            let end = start
                .checked_add(node.name_span.len as usize)
                .ok_or_else(|| {
                    crate::CoreError::InvalidInput("corrupt snapshot: name span overflow".into())
                })?;
            if self.name_slab.get(start..end).is_none() {
                return Err(crate::CoreError::InvalidInput(format!(
                    "corrupt snapshot: invalid name span on node {idx}"
                )));
            }
            for link in [node.parent, node.first_child, node.next_sibling] {
                if link.is_some() && link.index() >= n {
                    return Err(crate::CoreError::InvalidInput(format!(
                        "corrupt snapshot: out-of-bounds node link on node {idx}"
                    )));
                }
            }
            if !node.is_dir() && node.first_child.is_some() {
                return Err(crate::CoreError::InvalidInput(format!(
                    "corrupt snapshot: non-directory node {idx} has children"
                )));
            }
            if (node.ext_id.0 as usize) >= self.extensions.len() {
                return Err(crate::CoreError::InvalidInput(format!(
                    "corrupt snapshot: invalid extension id on node {idx}"
                )));
            }
        }
        let mut visited = vec![false; n];
        let mut stack = vec![self.root_id()];
        while let Some(id) = stack.pop() {
            let idx = id.index();
            if visited[idx] {
                return Err(crate::CoreError::InvalidInput(
                    "corrupt snapshot: cycle detected in folder tree".into(),
                ));
            }
            visited[idx] = true;
            let mut child = self.nodes[idx].first_child;
            let mut sibling_steps = 0usize;
            while child.is_some() {
                sibling_steps += 1;
                if sibling_steps > n {
                    return Err(crate::CoreError::InvalidInput(
                        "corrupt snapshot: sibling cycle detected".into(),
                    ));
                }
                if self.nodes[child.index()].parent != id {
                    return Err(crate::CoreError::InvalidInput(format!(
                        "corrupt snapshot: parent link mismatch on node {}",
                        child.index()
                    )));
                }
                stack.push(child);
                child = self.nodes[child.index()].next_sibling;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::FilterSpec;

    #[test]
    fn aggregates_recursive_sizes_and_recalculates_on_tombstone_with_active_filter() {
        let mut store = ScanStore::new("D:\\root", ScanMode::Win32);
        let sub = store.add_node(store.root_id(), "sub", NodeFlags::DIR, 0, 0, 100, 100, 100, 0);
        let mp4 = store.add_node(sub, "clip.mp4", NodeFlags::empty(), 500, 512, 200, 100, 200, 0);
        let txt = store.add_node(sub, "note.txt", NodeFlags::empty(), 50, 64, 150, 100, 150, 0);
        store.finalize_aggregation();
        assert_eq!(store.node(store.root_id()).logical_size, 550);
        assert_eq!(store.node(store.root_id()).file_count, 2);

        store
            .apply_filter(FilterSpec {
                include_globs: vec!["*.mp4".into()],
                ..Default::default()
            })
            .unwrap();
        assert_eq!(store.effective_sizes(store.root_id()), (500, 512, 1));

        store.tombstone_subtree(mp4);
        assert_eq!(store.node(store.root_id()).logical_size, 50);
        assert_eq!(store.effective_sizes(store.root_id()), (0, 0, 0));
        // Re-tombstoning or clearing filter must never underflow
        store.tombstone_subtree(mp4);
        store.clear_filter();
        assert_eq!(store.effective_sizes(store.root_id()), (50, 64, 1));
        let _ = txt;
    }

    #[test]
    fn node_path_joins_cleanly_for_drive_and_folder_roots() {
        let mut drive_store = ScanStore::new("C:\\", ScanMode::NtfsMft);
        let win = drive_store.add_node(
            drive_store.root_id(),
            "Windows",
            NodeFlags::DIR,
            0,
            0,
            10,
            10,
            10,
            1,
        );
        let exe = drive_store.add_node(
            win,
            "explorer.exe",
            NodeFlags::empty(),
            100,
            128,
            20,
            10,
            20,
            2,
        );
        assert_eq!(drive_store.node_path(drive_store.root_id()), "C:\\");
        assert_eq!(drive_store.node_path(win), "C:\\Windows");
        assert_eq!(drive_store.node_path(exe), "C:\\Windows\\explorer.exe");

        let mut folder_store = ScanStore::new("D:\\root", ScanMode::Win32);
        let sub = folder_store.add_node(
            folder_store.root_id(),
            "sub",
            NodeFlags::DIR,
            0,
            0,
            10,
            10,
            10,
            0,
        );
        let file = folder_store.add_node(
            sub,
            "a.bin",
            NodeFlags::empty(),
            1,
            4,
            10,
            10,
            10,
            0,
        );
        assert_eq!(folder_store.node_path(folder_store.root_id()), "D:\\root");
        assert_eq!(folder_store.node_path(file), "D:\\root\\sub\\a.bin");
    }

    #[test]
    fn node_path_omits_combined_root_label_for_combined_scan_targets() {
        let mut store = ScanStore::new("[Combined Scan]", ScanMode::Combined);
        let root = store.root_id();
        let c_drive = store.add_node(root, "C:\\", NodeFlags::DIR, 0, 0, 10, 10, 10, 0);
        let users = store.add_node(c_drive, "Users", NodeFlags::DIR, 0, 0, 10, 10, 10, 0);
        let alice_file = store.add_node(users, "note.txt", NodeFlags::empty(), 10, 16, 10, 10, 10, 0);
        let d_proj = store.add_node(root, "D:\\Projects", NodeFlags::DIR, 0, 0, 10, 10, 10, 0);
        let readme = store.add_node(d_proj, "README.md", NodeFlags::empty(), 20, 24, 10, 10, 10, 0);
        let unc = store.add_node(root, "\\\\server\\share", NodeFlags::DIR, 0, 0, 10, 10, 10, 0);
        let share_file = store.add_node(unc, "data.bin", NodeFlags::empty(), 30, 32, 10, 10, 10, 0);

        assert_eq!(store.node_path(root), "[Combined Scan]");
        assert_eq!(store.node_path(c_drive), "C:\\");
        assert_eq!(store.node_path(users), "C:\\Users");
        assert_eq!(store.node_path(alice_file), "C:\\Users\\note.txt");
        assert_eq!(store.node_path(d_proj), "D:\\Projects");
        assert_eq!(store.node_path(readme), "D:\\Projects\\README.md");
        assert_eq!(store.node_path(unc), "\\\\server\\share");
        assert_eq!(store.node_path(share_file), "\\\\server\\share\\data.bin");
    }

    #[test]
    fn node_path_handles_posix_root_and_combined_and_cross_os_snapshots() {
        let mut apfs = ScanStore::new("/", ScanMode::Apfs);
        let users = apfs.add_node(apfs.root_id(), "Users", NodeFlags::DIR, 0, 0, 10, 10, 10, 1);
        let alice = apfs.add_node(users, "alice", NodeFlags::DIR, 0, 0, 10, 10, 10, 2);
        let doc = apfs.add_node(alice, "notes.md", NodeFlags::empty(), 42, 4096, 10, 10, 10, 3);
        assert_eq!(apfs.node_path(apfs.root_id()), "/");
        assert_eq!(apfs.node_path(users), "/Users");
        assert_eq!(apfs.node_path(alice), "/Users/alice");
        assert_eq!(apfs.node_path(doc), "/Users/alice/notes.md");

        let mut posix = ScanStore::new("/var/log", ScanMode::Posix);
        let sys = posix.add_node(posix.root_id(), "system.log", NodeFlags::empty(), 10, 4096, 1, 1, 1, 0);
        assert_eq!(posix.node_path(posix.root_id()), "/var/log");
        assert_eq!(posix.node_path(sys), "/var/log/system.log");

        let mut combined = ScanStore::new("Combined", ScanMode::Combined);
        let home = combined.add_node(combined.root_id(), "/Users/alice", NodeFlags::DIR, 0, 0, 1, 1, 1, 0);
        let docs = combined.add_node(home, "Docs", NodeFlags::DIR, 0, 0, 1, 1, 1, 0);
        let posix_root = combined.add_node(combined.root_id(), "/", NodeFlags::DIR, 0, 0, 1, 1, 1, 0);
        let root_users = combined.add_node(posix_root, "Users", NodeFlags::DIR, 0, 0, 1, 1, 1, 0);
        assert_eq!(combined.node_path(home), "/Users/alice");
        assert_eq!(combined.node_path(docs), "/Users/alice/Docs");
        assert_eq!(combined.node_path(posix_root), "/");
        assert_eq!(combined.node_path(root_users), "/Users");

        let mut win = ScanStore::new(r"C:\", ScanMode::NtfsMft);
        let win_users = win.add_node(win.root_id(), "Users", NodeFlags::DIR, 0, 0, 1, 1, 1, 1);
        assert_eq!(win.node_path(win.root_id()), r"C:\");
        assert_eq!(win.node_path(win_users), r"C:\Users");

        // Verify JSON camelCase serialization of new ScanMode variants
        assert_eq!(serde_json::to_string(&ScanMode::Apfs).unwrap(), "\"apfs\"");
        assert_eq!(serde_json::to_string(&ScanMode::Posix).unwrap(), "\"posix\"");

        // Verify postcard discriminant indices preserve .cdsnap v1 compatibility
        assert_eq!(postcard::to_stdvec(&ScanMode::NtfsMft).unwrap(), vec![0]);
        assert_eq!(postcard::to_stdvec(&ScanMode::Win32).unwrap(), vec![1]);
        assert_eq!(postcard::to_stdvec(&ScanMode::Combined).unwrap(), vec![2]);
        assert_eq!(postcard::to_stdvec(&ScanMode::ImportedCsv).unwrap(), vec![3]);
        assert_eq!(postcard::to_stdvec(&ScanMode::Ssh).unwrap(), vec![4]);
        assert_eq!(postcard::to_stdvec(&ScanMode::Apfs).unwrap(), vec![5]);
        assert_eq!(postcard::to_stdvec(&ScanMode::Posix).unwrap(), vec![6]);
    }

    #[test]
    fn interns_lowercase_extensions_and_exposes_metadata_helpers() {
        let mut store = ScanStore::new("D:\\root", ScanMode::Combined);
        let dir = store.add_node(store.root_id(), "foo.bar", NodeFlags::DIR, 0, 0, 1, 1, 1, 0);
        let upper = store.add_node(dir, "CLIP.MP4", NodeFlags::empty(), 10, 16, 1, 1, 1, 0);
        let lower = store.add_node(dir, "other.mp4", NodeFlags::empty(), 20, 24, 1, 1, 1, 0);
        let dotfile = store.add_node(dir, ".gitignore", NodeFlags::empty(), 5, 8, 1, 1, 1, 0);
        let env_local = store.add_node(dir, ".env.local", NodeFlags::empty(), 5, 8, 1, 1, 1, 0);

        assert_eq!(store.extension(dir), "");
        assert_eq!(store.node(dir).ext_id, ExtensionId::NONE);
        assert_eq!(store.extension(upper), "mp4");
        assert_eq!(store.extension(lower), "mp4");
        assert_eq!(store.node(upper).ext_id, store.node(lower).ext_id);
        assert_eq!(store.extension(dotfile), "");
        assert_eq!(store.extension(env_local), "local");
        assert_eq!(store.len(), 6);
        assert_eq!(store.scan_mode(), ScanMode::Combined);
        assert_eq!(store.root_path(), "D:\\root");
        assert_eq!(store.name(upper), "CLIP.MP4");
        assert_eq!(store.children_of(dir).count(), 4);
    }

    #[test]
    fn mark_hardlink_deduped_updates_base_and_active_filter_idempotently() {
        let mut store = ScanStore::new("D:\\root", ScanMode::NtfsMft);
        let sub = store.add_node(store.root_id(), "sub", NodeFlags::DIR, 0, 0, 10, 10, 10, 0);
        let a = store.add_node(sub, "a.mp4", NodeFlags::empty(), 100, 128, 10, 10, 10, 1);
        let b = store.add_node(sub, "b.mp4", NodeFlags::empty(), 100, 128, 10, 10, 10, 1);
        let c = store.add_node(sub, "c.txt", NodeFlags::empty(), 50, 64, 10, 10, 10, 2);
        store.finalize_aggregation();

        store
            .apply_filter(FilterSpec {
                include_globs: vec!["*.mp4".into()],
                ..Default::default()
            })
            .unwrap();
        assert_eq!(store.effective_sizes(store.root_id()), (200, 256, 2));

        // Dedupe matching file
        store.mark_hardlink_deduped(b);
        assert!(store.node(b).flags.contains(NodeFlags::HARDLINK_DEDUPED));
        assert_eq!(store.node(b).allocated_size, 0);
        assert_eq!(store.node(b).logical_size, 100);
        assert_eq!(store.node(sub).allocated_size, 192);
        assert_eq!(store.node(store.root_id()).allocated_size, 192);
        assert_eq!(store.effective_sizes(store.root_id()), (200, 128, 2));

        // Idempotent second call must not subtract again
        store.mark_hardlink_deduped(b);
        assert_eq!(store.node(store.root_id()).allocated_size, 192);
        assert_eq!(store.effective_sizes(store.root_id()), (200, 128, 2));

        // Dedupe non-matching file updates base only, not overlay
        store.mark_hardlink_deduped(c);
        assert_eq!(store.node(store.root_id()).allocated_size, 128);
        assert_eq!(store.effective_sizes(store.root_id()), (200, 128, 2));

        store.clear_filter();
        assert_eq!(store.effective_sizes(store.root_id()), (250, 128, 3));
        let _ = a;
    }

    #[test]
    fn mark_hardlink_deduped_on_directory_is_a_noop() {
        let mut store = ScanStore::new("D:\\root", ScanMode::NtfsMft);
        let sub = store.add_node(store.root_id(), "sub", NodeFlags::DIR, 0, 0, 10, 10, 10, 1);
        let file = store.add_node(sub, "a.bin", NodeFlags::empty(), 100, 128, 10, 10, 10, 2);
        store.finalize_aggregation();

        store
            .apply_filter(FilterSpec {
                include_globs: vec!["*.bin".into()],
                ..Default::default()
            })
            .unwrap();

        store.mark_hardlink_deduped(sub);
        assert!(!store.node(sub).flags.contains(NodeFlags::HARDLINK_DEDUPED));
        assert_eq!(store.node(sub).allocated_size, 128);
        assert_eq!(store.node(store.root_id()).allocated_size, 128);
        assert_eq!(store.node(file).allocated_size, 128);
        assert_eq!(store.effective_sizes(store.root_id()), (100, 128, 1));
    }

    #[test]
    fn tombstone_subtree_handles_nested_dirs_max_mtime_and_active_filter() {
        let mut store = ScanStore::new("D:\\root", ScanMode::Win32);
        let dir_a = store.add_node(store.root_id(), "a", NodeFlags::DIR, 0, 0, 10, 10, 10, 0);
        let dir_b = store.add_node(dir_a, "b", NodeFlags::DIR, 0, 0, 20, 20, 20, 0);
        let keep = store.add_node(store.root_id(), "keep.txt", NodeFlags::empty(), 30, 32, 50, 10, 50, 0);
        let del1 = store.add_node(dir_b, "one.mp4", NodeFlags::empty(), 100, 128, 900, 10, 900, 0);
        let _del2 = store.add_node(dir_b, "two.tmp", NodeFlags::empty(), 40, 64, 500, 10, 500, 0);
        store.finalize_aggregation();

        assert_eq!(store.node(store.root_id()).folder_count, 2);
        assert_eq!(store.node(store.root_id()).max_mtime_secs, 900);

        store
            .apply_filter(FilterSpec {
                include_globs: vec!["*.mp4;*.txt".into()],
                ..Default::default()
            })
            .unwrap();
        assert!(store.is_node_visible(dir_a));
        assert!(store.is_node_visible(dir_b));
        assert_eq!(store.effective_sizes(store.root_id()), (130, 160, 2));

        // Tombstone del1 first, then entire dir_a subtree (must not double-subtract del1)
        store.tombstone_subtree(del1);
        assert!(!store.is_node_visible(del1));
        assert!(!store.is_node_visible(dir_b));
        assert!(!store.is_node_visible(dir_a));
        assert_eq!(store.effective_sizes(store.root_id()), (30, 32, 1));
        assert_eq!(store.node(store.root_id()).max_mtime_secs, 500);

        store.tombstone_subtree(dir_a);
        assert_eq!(store.node(store.root_id()).logical_size, 30);
        assert_eq!(store.node(store.root_id()).allocated_size, 32);
        assert_eq!(store.node(store.root_id()).file_count, 1);
        assert_eq!(store.node(store.root_id()).folder_count, 0);
        assert_eq!(store.node(store.root_id()).max_mtime_secs, 50);
        assert!(store.is_node_visible(keep));
        assert_eq!(store.effective_sizes(store.root_id()), (30, 32, 1));
    }

    #[test]
    fn tombstone_root_zeroes_store_safely() {
        let mut store = ScanStore::new("D:\\root", ScanMode::ImportedCsv);
        store.add_node(store.root_id(), "x.bin", NodeFlags::empty(), 100, 128, 10, 10, 10, 0);
        store.finalize_aggregation();
        store
            .apply_filter(FilterSpec {
                include_globs: vec!["*.bin".into()],
                ..Default::default()
            })
            .unwrap();
        store.tombstone_subtree(store.root_id());
        store.tombstone_subtree(store.root_id());
        assert_eq!(store.node(store.root_id()).logical_size, 0);
        assert_eq!(store.effective_sizes(store.root_id()), (0, 0, 0));
        assert!(!store.is_node_visible(store.root_id()));
    }

    #[test]
    fn validate_integrity_rejects_cyclic_parent_and_structural_invariants() {
        let mut store = ScanStore::new("D:\\root", ScanMode::Win32);
        let dir = store.add_node(store.root_id(), "dir", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        let file = store.add_node(dir, "file.txt", NodeFlags::empty(), 10, 16, 0, 0, 0, 0);
        store.finalize_aggregation();
        assert!(store.validate_integrity().is_ok());

        // Cyclic parent pointer on child node.
        let mut bad_parent = store.clone();
        bad_parent.nodes[dir.index()].parent = file;
        assert!(matches!(
            bad_parent.validate_integrity(),
            Err(crate::CoreError::InvalidInput(_))
        ));

        // Root must not have a parent.
        let mut bad_root_parent = store.clone();
        bad_root_parent.nodes[0].parent = dir;
        assert!(matches!(
            bad_root_parent.validate_integrity(),
            Err(crate::CoreError::InvalidInput(_))
        ));

        // Root must be a directory.
        let mut bad_root_kind = store.clone();
        bad_root_kind.nodes[0].flags = NodeFlags::empty();
        assert!(matches!(
            bad_root_kind.validate_integrity(),
            Err(crate::CoreError::InvalidInput(_))
        ));

        // Non-directory node must not have children.
        let mut bad_file_child = store;
        bad_file_child.nodes[file.index()].first_child = dir;
        assert!(matches!(
            bad_file_child.validate_integrity(),
            Err(crate::CoreError::InvalidInput(_))
        ));
    }
}
