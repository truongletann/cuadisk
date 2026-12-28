use std::collections::{HashMap, HashSet};

use globset::GlobSet;

use crate::scanner::mft_parser::{ParsedMftRecord, NTFS_FIXUP_STRIDE};
use crate::scanner::win32_walker::{build_excludes, is_excluded};
use crate::scanner::{ScanCancelToken, ScanMode, ScanProgress, TopChildPreview};
use crate::{CoreResult, NodeFlags, NodeId, ScanStore};

pub const NTFS_METADATA_DIR_NAME: &str = "[NTFS Metadata]";
pub const NTFS_ROOT_FRN: u64 = 5;
pub const NTFS_SYSTEM_FRN_LIMIT: u64 = 16;

const MFT_CHUNK_TARGET_BYTES: usize = 4 * 1024 * 1024;
#[cfg(windows)]
const PROGRESS_INTERVAL_MS: u64 = 100;
#[cfg(windows)]
const TOP_CHILDREN_LIMIT: usize = 10;

#[derive(Clone, Copy)]
enum DirState {
    Node(NodeId),
    Excluded,
    Orphan,
}

fn get_or_create_metadata_dir(store: &mut ScanStore, slot: &mut Option<NodeId>) -> NodeId {
    if let Some(id) = *slot {
        return id;
    }
    let root = store.root_id();
    let id = store.add_node(
        root,
        NTFS_METADATA_DIR_NAME,
        NodeFlags::DIR | NodeFlags::SYSTEM,
        0,
        0,
        0,
        0,
        0,
        0,
    );
    *slot = Some(id);
    id
}

fn relative_slash_path(store: &ScanStore, parent: NodeId, name: &str) -> String {
    let root = store.root_id();
    if parent == root || parent.is_none() {
        return name.to_string();
    }
    let mut parts = vec![name];
    let mut cur = parent;
    while cur.is_some() && cur != root {
        parts.push(store.name(cur));
        cur = store.node(cur).parent;
    }
    parts.reverse();
    parts.join("/")
}

fn entry_is_excluded(
    excludes: &Option<GlobSet>,
    store: &ScanStore,
    parent: NodeId,
    name: &str,
) -> bool {
    if excludes.is_none() {
        return false;
    }
    let rel = relative_slash_path(store, parent, name);
    is_excluded(excludes, name, &rel)
}

fn ensure_dir(
    target_frn: u64,
    dir_records: &HashMap<u64, &ParsedMftRecord>,
    dir_cache: &mut HashMap<u64, DirState>,
    store: &mut ScanStore,
    metadata_dir: &mut Option<NodeId>,
    excludes: &Option<GlobSet>,
) -> DirState {
    if let Some(&state) = dir_cache.get(&target_frn) {
        return state;
    }

    let mut chain: Vec<&ParsedMftRecord> = Vec::new();
    let mut in_chain: HashSet<u64> = HashSet::new();
    let mut cur = target_frn;

    let mut parent_state = loop {
        if let Some(&state) = dir_cache.get(&cur) {
            break state;
        }
        if !in_chain.insert(cur) {
            break DirState::Orphan;
        }
        let Some(&rec) = dir_records.get(&cur) else {
            break DirState::Orphan;
        };
        chain.push(rec);
        cur = rec.parent_frn;
    };

    let root = store.root_id();
    for rec in chain.into_iter().rev() {
        let parent_node = match parent_state {
            DirState::Excluded => {
                dir_cache.insert(rec.frn, DirState::Excluded);
                continue;
            }
            DirState::Orphan => get_or_create_metadata_dir(store, metadata_dir),
            DirState::Node(id) => {
                if rec.frn < NTFS_SYSTEM_FRN_LIMIT && id == root {
                    get_or_create_metadata_dir(store, metadata_dir)
                } else {
                    id
                }
            }
        };

        if entry_is_excluded(excludes, store, parent_node, &rec.name) {
            dir_cache.insert(rec.frn, DirState::Excluded);
            parent_state = DirState::Excluded;
            continue;
        }

        let id = store.add_node(
            parent_node,
            &rec.name,
            rec.flags | NodeFlags::DIR,
            0,
            0,
            rec.mtime_secs,
            rec.ctime_secs,
            rec.atime_secs,
            rec.frn,
        );
        dir_cache.insert(rec.frn, DirState::Node(id));
        parent_state = DirState::Node(id);
    }

    dir_cache.get(&target_frn).copied().unwrap_or(DirState::Orphan)
}

pub(crate) fn build_store_from_mft_records(
    root_path: &str,
    records: Vec<ParsedMftRecord>,
    exclude_patterns: &[String],
) -> CoreResult<ScanStore> {
    let excludes = build_excludes(exclude_patterns)?;
    let mut store = ScanStore::new(root_path, ScanMode::NtfsMft);
    let root = store.root_id();

    let mut dir_records: HashMap<u64, &ParsedMftRecord> = HashMap::new();
    for rec in &records {
        if rec.is_dir && rec.frn != NTFS_ROOT_FRN {
            dir_records.entry(rec.frn).or_insert(rec);
        }
    }

    let mut dir_cache: HashMap<u64, DirState> = HashMap::with_capacity(dir_records.len() + 1);
    dir_cache.insert(NTFS_ROOT_FRN, DirState::Node(root));
    let mut metadata_dir: Option<NodeId> = None;

    for &frn in dir_records.keys() {
        ensure_dir(
            frn,
            &dir_records,
            &mut dir_cache,
            &mut store,
            &mut metadata_dir,
            &excludes,
        );
    }

    let mut allocated_frn_seen: HashSet<u64> = HashSet::new();
    for rec in &records {
        if rec.is_dir || rec.frn == NTFS_ROOT_FRN {
            continue;
        }
        let fallback_link = [(rec.parent_frn, rec.name.clone())];
        let links: &[(u64, String)] = if rec.links.is_empty() {
            &fallback_link
        } else {
            &rec.links
        };

        for (parent_frn, link_name) in links {
            let parent_node = if rec.frn < NTFS_SYSTEM_FRN_LIMIT && *parent_frn == NTFS_ROOT_FRN {
                get_or_create_metadata_dir(&mut store, &mut metadata_dir)
            } else {
                match ensure_dir(
                    *parent_frn,
                    &dir_records,
                    &mut dir_cache,
                    &mut store,
                    &mut metadata_dir,
                    &excludes,
                ) {
                    DirState::Excluded => continue,
                    DirState::Orphan => get_or_create_metadata_dir(&mut store, &mut metadata_dir),
                    DirState::Node(id) => id,
                }
            };

            if entry_is_excluded(&excludes, &store, parent_node, link_name) {
                continue;
            }

            let is_secondary_link = !allocated_frn_seen.insert(rec.frn);
            let mut flags = rec.flags;
            let allocated = if is_secondary_link {
                flags |= NodeFlags::HARDLINK_DEDUPED;
                0
            } else {
                rec.allocated_size
            };

            store.add_node(
                parent_node,
                link_name,
                flags,
                rec.logical_size,
                allocated,
                rec.mtime_secs,
                rec.ctime_secs,
                rec.atime_secs,
                rec.frn,
            );
        }
    }

    store.finalize_aggregation();
    Ok(store)
}

#[cfg(windows)]
struct OwnedHandle(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NtfsVolumeGeometry {
    bytes_per_sector: u64,
    bytes_per_cluster: u64,
    record_size: usize,
    mft_valid_data_length: u64,
    mft_start_lcn: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MftExtent {
    lcn: i64,
    clusters: u64,
}

fn read_i64_le(buf: &[u8], off: usize) -> i64 {
    i64::from_le_bytes([
        buf[off],
        buf[off + 1],
        buf[off + 2],
        buf[off + 3],
        buf[off + 4],
        buf[off + 5],
        buf[off + 6],
        buf[off + 7],
    ])
}

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

fn compute_chunk_cap(record_size: usize, sector_size: usize) -> usize {
    let g = gcd(record_size, sector_size);
    let unit = if g == 0 {
        sector_size.max(record_size).max(1)
    } else {
        (record_size / g).saturating_mul(sector_size).max(1)
    };
    (MFT_CHUNK_TARGET_BYTES / unit).max(1).saturating_mul(unit)
}

fn validate_ntfs_geometry(
    bytes_per_sector: u32,
    bytes_per_cluster: u32,
    bytes_per_file_record_segment: u32,
    mft_valid_data_length: i64,
    mft_start_lcn: i64,
) -> CoreResult<NtfsVolumeGeometry> {
    let bps = u64::from(bytes_per_sector);
    let bpc = u64::from(bytes_per_cluster);
    let record_size = usize::try_from(bytes_per_file_record_segment).map_err(|_| {
        crate::CoreError::Other("invalid NTFS BytesPerFileRecordSegment".into())
    })?;
    let valid_len = u64::try_from(mft_valid_data_length)
        .map_err(|_| crate::CoreError::Other("invalid NTFS MftValidDataLength".into()))?;

    if bps < 512
        || !bps.is_power_of_two()
        || bpc < bps
        || !bpc.is_multiple_of(bps)
        || record_size < NTFS_FIXUP_STRIDE
        || !record_size.is_multiple_of(NTFS_FIXUP_STRIDE)
        || mft_start_lcn < 0
    {
        return Err(crate::CoreError::Other(
            "unexpected NTFS volume geometry values".into(),
        ));
    }

    Ok(NtfsVolumeGeometry {
        bytes_per_sector: bps,
        bytes_per_cluster: bpc,
        record_size,
        mft_valid_data_length: valid_len,
        mft_start_lcn,
    })
}

fn decode_retrieval_pointers(
    bytes: &[u8],
    expected_starting_vcn: i64,
    more_data: bool,
    out_extents: &mut Vec<MftExtent>,
) -> Result<Option<i64>, &'static str> {
    if bytes.len() < 16 {
        return Err("truncated retrieval pointers header");
    }
    let extent_count = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let starting_vcn = read_i64_le(bytes, 8);
    if starting_vcn > expected_starting_vcn {
        return Err("VCN gap in retrieval pointers page");
    }
    if extent_count == 0 {
        return if more_data {
            Err("empty retrieval pointers page with ERROR_MORE_DATA")
        } else {
            Ok(None)
        };
    }

    let mut cur_vcn = starting_vcn;
    let mut high_water_vcn = expected_starting_vcn;
    let mut off = 16usize;
    for _ in 0..extent_count {
        if off + 16 > bytes.len() {
            return Err("truncated retrieval pointers extent entry");
        }
        let end_vcn = read_i64_le(bytes, off);
        let lcn = read_i64_le(bytes, off + 8);
        off += 16;

        if end_vcn <= cur_vcn {
            return Err("non-increasing NextVcn in retrieval pointers");
        }
        if end_vcn > high_water_vcn {
            let trimmed_start = cur_vcn.max(high_water_vcn);
            let delta = trimmed_start - cur_vcn;
            let trimmed_lcn = if lcn < 0 {
                -1
            } else {
                lcn.saturating_add(delta)
            };
            out_extents.push(MftExtent {
                lcn: trimmed_lcn,
                clusters: (end_vcn - trimmed_start) as u64,
            });
            high_water_vcn = end_vcn;
        }
        cur_vcn = end_vcn;
    }

    if more_data {
        if high_water_vcn <= expected_starting_vcn {
            return Err("no forward VCN progress with ERROR_MORE_DATA");
        }
        Ok(Some(high_water_vcn))
    } else {
        Ok(None)
    }
}

struct MftStreamCursor {
    record_size: usize,
    stream_pos: u64,
    carry: Vec<u8>,
    carry_offset: u64,
    work_buf: Vec<u8>,
}

impl MftStreamCursor {
    fn new(record_size: usize) -> Self {
        Self {
            record_size,
            stream_pos: 0,
            carry: Vec::new(),
            carry_offset: 0,
            work_buf: Vec::new(),
        }
    }

    #[inline]
    fn stream_pos(&self) -> u64 {
        self.stream_pos
    }

    fn skip_sparse(&mut self, skipped_bytes: u64) {
        self.carry.clear();
        self.stream_pos = self.stream_pos.saturating_add(skipped_bytes);
    }

    fn feed_data(&mut self, data: &mut [u8], on_batch: impl FnOnce(u64, &mut [u8])) {
        if data.is_empty() {
            return;
        }
        let rec_sz = self.record_size;
        let rec_sz_u64 = rec_sz as u64;
        let data_start = self.stream_pos;
        self.stream_pos = self.stream_pos.saturating_add(data.len() as u64);

        if self.carry.is_empty() {
            let rem = (data_start % rec_sz_u64) as usize;
            let lead_skip = if rem == 0 { 0 } else { rec_sz - rem };
            if data.len() <= lead_skip {
                return;
            }
            let aligned_start = data_start + lead_skip as u64;
            let aligned = &mut data[lead_skip..];
            let full_len = (aligned.len() / rec_sz) * rec_sz;
            if full_len < aligned.len() {
                self.carry.extend_from_slice(&aligned[full_len..]);
                self.carry_offset = aligned_start + full_len as u64;
            }
            if full_len > 0 {
                on_batch(aligned_start / rec_sz_u64, &mut aligned[..full_len]);
            }
        } else {
            let combined_start = self.carry_offset;
            self.work_buf.clear();
            self.work_buf.reserve(self.carry.len() + data.len());
            self.work_buf.extend_from_slice(&self.carry);
            self.work_buf.extend_from_slice(data);
            self.carry.clear();

            let full_len = (self.work_buf.len() / rec_sz) * rec_sz;
            if full_len < self.work_buf.len() {
                self.carry.extend_from_slice(&self.work_buf[full_len..]);
                self.carry_offset = combined_start + full_len as u64;
            }
            if full_len > 0 {
                on_batch(combined_start / rec_sz_u64, &mut self.work_buf[..full_len]);
            }
        }
    }
}

#[cfg(windows)]
fn open_volume_handle(drive_letter: char) -> crate::CoreResult<OwnedHandle> {
    use std::path::Path;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, GENERIC_READ};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_SEQUENTIAL_SCAN, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    let volume_path = format!(r"\\.\{drive_letter}:");
    let wide = crate::scanner::win32_walker::path_to_wide_null(Path::new(&volume_path));
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_SEQUENTIAL_SCAN,
            None,
        )
    }
    .map_err(|err| {
        if err.code() == ERROR_ACCESS_DENIED.to_hresult() {
            crate::CoreError::AccessDenied(format!(
                "administrator privileges required to read raw NTFS volume {volume_path}"
            ))
        } else {
            let code = err.code().0;
            let io_err = if (code as u32) & 0xFFFF_0000 == 0x8007_0000 {
                std::io::Error::from_raw_os_error(code & 0xFFFF)
            } else {
                std::io::Error::other(err.to_string())
            };
            crate::CoreError::Io(io_err)
        }
    })?;
    Ok(OwnedHandle(handle))
}

#[cfg(windows)]
fn query_ntfs_volume_data(
    handle: windows::Win32::Foundation::HANDLE,
) -> crate::CoreResult<NtfsVolumeGeometry> {
    use std::mem::size_of;
    use windows::Win32::System::Ioctl::{FSCTL_GET_NTFS_VOLUME_DATA, NTFS_VOLUME_DATA_BUFFER};
    use windows::Win32::System::IO::DeviceIoControl;

    let mut vol_data = NTFS_VOLUME_DATA_BUFFER::default();
    let mut returned = 0u32;
    unsafe {
        DeviceIoControl(
            handle,
            FSCTL_GET_NTFS_VOLUME_DATA,
            None,
            0,
            Some((&mut vol_data as *mut NTFS_VOLUME_DATA_BUFFER).cast()),
            size_of::<NTFS_VOLUME_DATA_BUFFER>() as u32,
            Some(&mut returned),
            None,
        )
    }
    .map_err(|err| {
        crate::CoreError::Other(format!("FSCTL_GET_NTFS_VOLUME_DATA failed: {err}"))
    })?;

    validate_ntfs_geometry(
        vol_data.BytesPerSector,
        vol_data.BytesPerCluster,
        vol_data.BytesPerFileRecordSegment,
        vol_data.MftValidDataLength,
        vol_data.MftStartLcn,
    )
}

#[cfg(windows)]
fn query_mft_extents(drive_letter: char, geom: &NtfsVolumeGeometry) -> Vec<MftExtent> {
    use std::mem::size_of;
    use std::path::Path;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_MORE_DATA;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING,
    };
    use windows::Win32::System::Ioctl::{FSCTL_GET_RETRIEVAL_POINTERS, STARTING_VCN_INPUT_BUFFER};
    use windows::Win32::System::IO::DeviceIoControl;

    let contiguous_fallback = || {
        let clusters = geom.mft_valid_data_length.div_ceil(geom.bytes_per_cluster);
        if clusters == 0 {
            Vec::new()
        } else {
            vec![MftExtent {
                lcn: geom.mft_start_lcn,
                clusters,
            }]
        }
    };

    let mft_path = format!(r"\\.\{drive_letter}:\$MFT");
    let wide = crate::scanner::win32_walker::path_to_wide_null(Path::new(&mft_path));
    let Ok(handle) = (unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            Default::default(),
            None,
        )
    }) else {
        return contiguous_fallback();
    };
    let handle = OwnedHandle(handle);

    let mut out_buf = vec![0u64; 8192]; // 64 KiB, 8-byte aligned
    let out_bytes_len = (out_buf.len() * size_of::<u64>()) as u32;
    let mut extents = Vec::new();
    let mut next_vcn = 0i64;

    loop {
        let input = STARTING_VCN_INPUT_BUFFER {
            StartingVcn: next_vcn,
        };
        let mut returned = 0u32;
        let result = unsafe {
            DeviceIoControl(
                handle.0,
                FSCTL_GET_RETRIEVAL_POINTERS,
                Some((&input as *const STARTING_VCN_INPUT_BUFFER).cast()),
                size_of::<STARTING_VCN_INPUT_BUFFER>() as u32,
                Some(out_buf.as_mut_ptr().cast()),
                out_bytes_len,
                Some(&mut returned),
                None,
            )
        };

        let more_data = match result {
            Ok(()) => false,
            Err(err) if err.code() == ERROR_MORE_DATA.to_hresult() => true,
            Err(_) => return contiguous_fallback(),
        };

        let valid_bytes = (returned as usize).min(out_bytes_len as usize);
        let bytes = unsafe {
            std::slice::from_raw_parts(out_buf.as_ptr().cast::<u8>(), valid_bytes)
        };
        match decode_retrieval_pointers(bytes, next_vcn, more_data, &mut extents) {
            Ok(Some(vcn)) => next_vcn = vcn,
            Ok(None) => break,
            Err(_) => return contiguous_fallback(),
        }
    }

    if extents.is_empty() {
        contiguous_fallback()
    } else {
        extents
    }
}

#[cfg(windows)]
fn read_volume_at(
    handle: windows::Win32::Foundation::HANDLE,
    offset: i64,
    buf: &mut [u8],
) -> crate::CoreResult<usize> {
    use windows::Win32::Storage::FileSystem::{ReadFile, SetFilePointerEx, FILE_BEGIN};

    let mut new_pos = 0i64;
    unsafe { SetFilePointerEx(handle, offset, Some(&mut new_pos), FILE_BEGIN) }
        .map_err(|err| crate::CoreError::Other(format!("SetFilePointerEx failed: {err}")))?;

    let mut bytes_read = 0u32;
    let to_read = u32::try_from(buf.len()).unwrap_or(u32::MAX);
    unsafe { ReadFile(handle, Some(&mut buf[..to_read as usize]), Some(&mut bytes_read), None) }
        .map_err(|err| crate::CoreError::Other(format!("ReadFile failed on raw volume: {err}")))?;
    Ok(bytes_read as usize)
}

#[cfg(windows)]
fn final_top_children(store: &ScanStore) -> Vec<TopChildPreview> {
    let root = store.root_id();
    let mut items: Vec<TopChildPreview> = store
        .children_of(root)
        .map(|id| {
            let n = store.node(id);
            TopChildPreview {
                name: store.name(id).to_string(),
                bytes: n.allocated_size.max(n.logical_size),
                is_dir: n.is_dir(),
            }
        })
        .collect();
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    items.truncate(TOP_CHILDREN_LIMIT);
    items
}

#[cfg(windows)]
pub fn scan_ntfs_mft(
    drive_letter: char,
    exclude_patterns: &[String],
    cancel: &ScanCancelToken,
    on_progress: &(impl Fn(ScanProgress) + Send + Sync),
) -> CoreResult<ScanStore> {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Instant;
    use rayon::prelude::*;

    if !drive_letter.is_ascii_alphabetic() {
        return Err(crate::CoreError::InvalidInput(format!(
            "invalid drive letter: {drive_letter}"
        )));
    }
    let letter = drive_letter.to_ascii_uppercase();
    let start = Instant::now();
    let handle = open_volume_handle(letter)?;
    let geom = query_ntfs_volume_data(handle.0)?;
    let extents = query_mft_extents(letter, &geom);

    let record_size = geom.record_size;
    let sector_size = geom.bytes_per_sector as usize;
    let chunk_cap = compute_chunk_cap(record_size, sector_size);

    let mut read_buf = vec![0u8; chunk_cap];
    let mut cursor = MftStreamCursor::new(record_size);
    let mut records: Vec<ParsedMftRecord> = Vec::new();

    let files_scanned = AtomicU64::new(0);
    let folders_scanned = AtomicU64::new(0);
    let bytes_scanned = AtomicU64::new(0);
    let warnings_skipped = AtomicU64::new(0);
    let mut last_progress_ms = 0u64;

    'outer: for extent in extents {
        if cursor.stream_pos() >= geom.mft_valid_data_length {
            break;
        }
        let extent_bytes = extent.clusters.saturating_mul(geom.bytes_per_cluster);
        if extent.lcn < 0 {
            let skipped = extent_bytes.min(geom.mft_valid_data_length - cursor.stream_pos());
            cursor.skip_sparse(skipped);
            continue;
        }

        let mut extent_pos = 0u64;
        let base_disk_offset = extent.lcn.saturating_mul(geom.bytes_per_cluster as i64);

        while extent_pos < extent_bytes && cursor.stream_pos() < geom.mft_valid_data_length {
            if cancel.is_cancelled() {
                return Err(crate::CoreError::Cancelled);
            }

            let mft_rem = geom.mft_valid_data_length - cursor.stream_pos();
            let ext_rem = extent_bytes - extent_pos;
            let valid_len = mft_rem.min(ext_rem).min(chunk_cap as u64) as usize;
            let aligned_len = valid_len
                .div_ceil(sector_size)
                .saturating_mul(sector_size)
                .min(read_buf.len());
            if aligned_len == 0 {
                break;
            }

            let disk_offset = base_disk_offset.saturating_add(extent_pos as i64);
            let read_n = read_volume_at(handle.0, disk_offset, &mut read_buf[..aligned_len])?;
            if read_n == 0 {
                break 'outer;
            }
            let usable = read_n.min(valid_len);
            extent_pos = extent_pos.saturating_add(usable as u64);

            let mut emitted_batch = false;
            cursor.feed_data(&mut read_buf[..usable], |base_frn, batch| {
                emitted_batch = true;
                let chunk_records: Vec<ParsedMftRecord> = batch
                    .par_chunks_mut(record_size)
                    .enumerate()
                    .filter_map(|(local_idx, rec_buf)| {
                        match crate::scanner::mft_parser::parse_mft_record(
                            rec_buf,
                            NTFS_FIXUP_STRIDE,
                        ) {
                            Ok(Some(mut rec)) => {
                                rec.frn = base_frn + local_idx as u64;
                                if rec.is_dir {
                                    folders_scanned.fetch_add(1, Ordering::Relaxed);
                                } else {
                                    files_scanned.fetch_add(1, Ordering::Relaxed);
                                    bytes_scanned.fetch_add(
                                        rec.allocated_size.max(rec.logical_size),
                                        Ordering::Relaxed,
                                    );
                                }
                                Some(rec)
                            }
                            Ok(None) => None,
                            Err(_) => {
                                warnings_skipped.fetch_add(1, Ordering::Relaxed);
                                None
                            }
                        }
                    })
                    .collect();
                records.extend(chunk_records);
            });

            if !emitted_batch {
                continue;
            }

            let elapsed_ms = start.elapsed().as_millis() as u64;
            if elapsed_ms.saturating_sub(last_progress_ms) >= PROGRESS_INTERVAL_MS {
                last_progress_ms = elapsed_ms;
                on_progress(ScanProgress {
                    mode: ScanMode::NtfsMft,
                    files_scanned: files_scanned.load(Ordering::Relaxed),
                    folders_scanned: folders_scanned.load(Ordering::Relaxed),
                    bytes_scanned: bytes_scanned.load(Ordering::Relaxed),
                    elapsed_ms,
                    access_denied_count: 0,
                    top_children: Vec::new(),
                });
            }
        }
    }

    let _ = warnings_skipped.load(Ordering::Relaxed);
    let root_path = format!("{letter}:\\");
    let store = build_store_from_mft_records(&root_path, records, exclude_patterns)?;
    let root = store.node(store.root_id());
    on_progress(ScanProgress {
        mode: ScanMode::NtfsMft,
        files_scanned: u64::from(root.file_count),
        folders_scanned: u64::from(root.folder_count),
        bytes_scanned: root.allocated_size.max(root.logical_size),
        elapsed_ms: start.elapsed().as_millis() as u64,
        access_denied_count: 0,
        top_children: final_top_children(&store),
    });
    Ok(store)
}

#[cfg(not(windows))]
pub fn scan_ntfs_mft(
    _drive_letter: char,
    _exclude_patterns: &[String],
    _cancel: &ScanCancelToken,
    _on_progress: &(impl Fn(ScanProgress) + Send + Sync),
) -> CoreResult<ScanStore> {
    Err(crate::CoreError::Other(
        "NTFS MFT scanning is only supported on Windows".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NodeFlags;

    fn make_dir(frn: u64, parent_frn: u64, name: &str) -> ParsedMftRecord {
        ParsedMftRecord {
            frn,
            parent_frn,
            name: name.into(),
            is_dir: true,
            flags: NodeFlags::DIR,
            logical_size: 0,
            allocated_size: 0,
            mtime_secs: 100,
            ctime_secs: 100,
            atime_secs: 100,
            links: vec![(parent_frn, name.into())],
        }
    }

    fn make_file(
        frn: u64,
        parent_frn: u64,
        name: &str,
        logical_size: u64,
        allocated_size: u64,
    ) -> ParsedMftRecord {
        ParsedMftRecord {
            frn,
            parent_frn,
            name: name.into(),
            is_dir: false,
            flags: NodeFlags::empty(),
            logical_size,
            allocated_size,
            mtime_secs: 200,
            ctime_secs: 200,
            atime_secs: 200,
            links: vec![(parent_frn, name.into())],
        }
    }

    fn find_child(store: &ScanStore, parent: crate::NodeId, name: &str) -> Option<crate::NodeId> {
        store.children_of(parent).find(|&id| store.name(id) == name)
    }

    #[test]
    fn builds_nested_tree_even_when_children_precede_parents() {
        let records = vec![
            make_file(30, 20, "movie.mkv", 500, 4096),
            make_dir(20, 19, "Videos"),
            make_dir(19, NTFS_ROOT_FRN, "Users"),
            make_dir(NTFS_ROOT_FRN, NTFS_ROOT_FRN, "."),
        ];
        let store = build_store_from_mft_records(r"C:\", records, &[]).unwrap();
        let root = store.root_id();
        let users = find_child(&store, root, "Users").expect("Users dir missing");
        let videos = find_child(&store, users, "Videos").expect("Videos dir missing");
        let movie = find_child(&store, videos, "movie.mkv").expect("movie.mkv missing");
        assert_eq!(store.node_path(movie), r"C:\Users\Videos\movie.mkv");
        assert_eq!(store.node(root).logical_size, 500);
        assert_eq!(store.node(root).allocated_size, 4096);
        assert_eq!(store.node(root).file_count, 1);
        assert_eq!(store.node(root).folder_count, 2);
        assert!(find_child(&store, root, NTFS_METADATA_DIR_NAME).is_none());
    }

    #[test]
    fn deduplicates_allocated_size_across_hardlinks_sharing_frn() {
        let mut shared = make_file(42, 20, "link_a.bin", 1000, 4096);
        shared.links = vec![(20, "link_a.bin".into()), (21, "link_b.bin".into())];
        let dup_record = make_file(42, 21, "link_c.bin", 1000, 4096);

        let records = vec![
            make_dir(20, NTFS_ROOT_FRN, "DirA"),
            make_dir(21, NTFS_ROOT_FRN, "DirB"),
            shared,
            dup_record,
        ];
        let store = build_store_from_mft_records(r"D:\", records, &[]).unwrap();
        let root = store.root_id();
        let dir_a = find_child(&store, root, "DirA").unwrap();
        let dir_b = find_child(&store, root, "DirB").unwrap();
        let link_a = find_child(&store, dir_a, "link_a.bin").unwrap();
        let link_b = find_child(&store, dir_b, "link_b.bin").unwrap();
        let link_c = find_child(&store, dir_b, "link_c.bin").unwrap();

        assert!(!store.node(link_a).flags.contains(NodeFlags::HARDLINK_DEDUPED));
        assert_eq!(store.node(link_a).allocated_size, 4096);
        assert!(store.node(link_b).flags.contains(NodeFlags::HARDLINK_DEDUPED));
        assert_eq!(store.node(link_b).allocated_size, 0);
        assert!(store.node(link_c).flags.contains(NodeFlags::HARDLINK_DEDUPED));
        assert_eq!(store.node(link_c).allocated_size, 0);

        assert_eq!(store.node(root).allocated_size, 4096);
        assert_eq!(store.node(root).logical_size, 3000);
        assert_eq!(store.node(root).file_count, 3);
    }

    #[test]
    fn excluded_first_hardlink_does_not_dedupe_kept_second_hardlink() {
        let mut shared = make_file(77, 20, "skip.tmp", 512, 4096);
        shared.links = vec![(20, "skip.tmp".into()), (20, "keep.dat".into())];
        let records = vec![make_dir(20, NTFS_ROOT_FRN, "Data"), shared];
        let store =
            build_store_from_mft_records(r"D:\", records, &["*.tmp".into()]).unwrap();
        let data = find_child(&store, store.root_id(), "Data").unwrap();
        assert!(find_child(&store, data, "skip.tmp").is_none());
        let keep = find_child(&store, data, "keep.dat").unwrap();
        assert!(!store.node(keep).flags.contains(NodeFlags::HARDLINK_DEDUPED));
        assert_eq!(store.node(keep).allocated_size, 4096);
        assert_eq!(store.node(store.root_id()).allocated_size, 4096);
    }

    #[test]
    fn places_system_orphaned_and_cyclic_records_under_ntfs_metadata() {
        let records = vec![
            make_file(0, NTFS_ROOT_FRN, "$MFT", 10_000, 12_288),
            make_dir(11, NTFS_ROOT_FRN, "$Extend"),
            make_file(25, 11, "$Reparse", 256, 4096),
            make_file(50, 999, "orphan.bin", 128, 4096),
            make_dir(60, 61, "CycleA"),
            make_dir(61, 60, "CycleB"),
            make_file(62, 60, "inside_cycle.bin", 64, 4096),
            make_file(70, NTFS_ROOT_FRN, "normal.txt", 32, 4096),
        ];
        let store = build_store_from_mft_records(r"C:\", records, &[]).unwrap();
        let root = store.root_id();
        assert!(find_child(&store, root, "normal.txt").is_some());
        assert!(find_child(&store, root, "$MFT").is_none());

        let meta = find_child(&store, root, NTFS_METADATA_DIR_NAME)
            .expect("[NTFS Metadata] should exist");
        assert!(find_child(&store, meta, "$MFT").is_some());
        let extend = find_child(&store, meta, "$Extend").expect("$Extend under metadata");
        assert!(find_child(&store, extend, "$Reparse").is_some());
        assert!(find_child(&store, meta, "orphan.bin").is_some());
        assert_eq!(store.node(root).file_count, 5);
        assert_eq!(store.node(root).allocated_size, 12_288 + 4096 * 4);
    }

    #[test]
    fn excludes_matching_files_and_subtrees() {
        let records = vec![
            make_dir(20, NTFS_ROOT_FRN, "Cache"),
            make_file(21, 20, "nested.bin", 1000, 4096),
            make_dir(22, NTFS_ROOT_FRN, "Keep"),
            make_file(23, 22, "drop.tmp", 500, 4096),
            make_file(24, 22, "ok.txt", 200, 4096),
        ];
        let store = build_store_from_mft_records(
            r"C:\",
            records,
            &["Cache".into(), "*.tmp".into()],
        )
        .unwrap();
        let root = store.root_id();
        assert!(find_child(&store, root, "Cache").is_none());
        let keep = find_child(&store, root, "Keep").unwrap();
        assert!(find_child(&store, keep, "drop.tmp").is_none());
        assert!(find_child(&store, keep, "ok.txt").is_some());
        assert_eq!(store.node(root).file_count, 1);
        assert_eq!(store.node(root).logical_size, 200);
    }

    #[test]
    fn validates_4kn_geometry_and_aligns_chunk_cap_to_lcm() {
        let g4k = validate_ntfs_geometry(4096, 4096, 1024, 1_048_576, 16).unwrap();
        assert_eq!(g4k.bytes_per_sector, 4096);
        assert_eq!(g4k.record_size, 1024);

        let g4k_big = validate_ntfs_geometry(4096, 4096, 4096, 1_048_576, 16).unwrap();
        assert_eq!(g4k_big.record_size, 4096);

        assert!(validate_ntfs_geometry(512, 4096, 1024, 1_048_576, 16).is_ok());
        assert!(validate_ntfs_geometry(4096, 4096, 768, 1_048_576, 16).is_err());
        assert!(validate_ntfs_geometry(3072, 6144, 1024, 1_048_576, 16).is_err());
        assert!(validate_ntfs_geometry(512, 1536, 1024, 1_048_576, 16).is_ok());

        let cap_4k = compute_chunk_cap(1024, 4096);
        assert_eq!(cap_4k % 4096, 0);
        assert_eq!(cap_4k % 1024, 0);

        let cap_lcm = compute_chunk_cap(1536, 4096);
        assert_eq!(cap_lcm % 12_288, 0);
    }

    #[test]
    fn stream_cursor_handles_sparse_holes_and_unaligned_extents_without_splice_or_frn_drift() {
        // Case 1: unaligned data (512B) + sparse hole (1536B) -> record 2 at offset 2048
        let mut cursor = MftStreamCursor::new(1024);
        let mut part0 = vec![0xAAu8; 512];
        let mut seen = Vec::new();
        cursor.feed_data(&mut part0, |frn, buf| seen.push((frn, buf.to_vec())));
        assert!(seen.is_empty());

        cursor.skip_sparse(1536);
        assert_eq!(cursor.stream_pos(), 2048);
        let mut rec2 = vec![0x22u8; 1024];
        cursor.feed_data(&mut rec2, |frn, buf| seen.push((frn, buf.to_vec())));
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].0, 2);
        assert!(seen[0].1.iter().all(|&b| b == 0x22));

        // Case 2: sparse hole ending mid-record (at 1536B) discards partial leading 512B
        let mut cursor2 = MftStreamCursor::new(1024);
        let mut pre = vec![0xBBu8; 512];
        let mut seen2 = Vec::new();
        cursor2.feed_data(&mut pre, |frn, buf| seen2.push((frn, buf.to_vec())));
        cursor2.skip_sparse(1024); // stream_pos = 1536 (mid-record 1)
        let mut after_hole = Vec::with_capacity(1536);
        after_hole.extend_from_slice(&[0x11u8; 512]); // tail of missing record 1 -> discard
        after_hole.extend_from_slice(&[0x33u8; 1024]); // complete record 2
        cursor2.feed_data(&mut after_hole, |frn, buf| seen2.push((frn, buf.to_vec())));
        assert_eq!(seen2.len(), 1);
        assert_eq!(seen2[0].0, 2);
        assert!(seen2[0].1.iter().all(|&b| b == 0x33));

        // Case 3: consecutive unaligned data extents stitch cleanly without drift
        let mut cursor3 = MftStreamCursor::new(1024);
        let mut seen3 = Vec::new();
        let mut c0 = vec![0x44u8; 512];
        let mut c1 = vec![0x55u8; 1024];
        c1[..512].fill(0x44);
        let mut c2 = vec![0x55u8; 512];
        cursor3.feed_data(&mut c0, |frn, buf| seen3.push((frn, buf.to_vec())));
        cursor3.feed_data(&mut c1, |frn, buf| seen3.push((frn, buf.to_vec())));
        cursor3.feed_data(&mut c2, |frn, buf| seen3.push((frn, buf.to_vec())));
        assert_eq!(seen3.len(), 2);
        assert_eq!(seen3[0].0, 0);
        assert!(seen3[0].1.iter().all(|&b| b == 0x44));
        assert_eq!(seen3[1].0, 1);
        assert!(seen3[1].1.iter().all(|&b| b == 0x55));
    }

    fn build_rpb(starting_vcn: i64, entries: &[(i64, i64)]) -> Vec<u8> {
        let mut buf = Vec::with_capacity(16 + entries.len() * 16);
        buf.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&starting_vcn.to_le_bytes());
        for &(next_vcn, lcn) in entries {
            buf.extend_from_slice(&next_vcn.to_le_bytes());
            buf.extend_from_slice(&lcn.to_le_bytes());
        }
        buf
    }

    #[test]
    fn decode_retrieval_pointers_validates_pagination_and_trims_overlap() {
        let mut out = Vec::new();
        assert!(decode_retrieval_pointers(&[0u8; 8], 0, true, &mut out).is_err());

        let empty = build_rpb(0, &[]);
        assert!(decode_retrieval_pointers(&empty, 0, true, &mut out).is_err());
        assert_eq!(decode_retrieval_pointers(&empty, 0, false, &mut out), Ok(None));

        let non_advancing = build_rpb(10, &[(10, 500)]);
        assert!(decode_retrieval_pointers(&non_advancing, 10, true, &mut out).is_err());

        let gap = build_rpb(12, &[(20, 500)]);
        assert!(decode_retrieval_pointers(&gap, 10, false, &mut out).is_err());

        let truncated_entry = build_rpb(0, &[(10, 100)]);
        assert!(decode_retrieval_pointers(&truncated_entry[..24], 0, false, &mut out).is_err());

        let page1 = build_rpb(0, &[(10, 100), (14, -1)]);
        let next = decode_retrieval_pointers(&page1, 0, true, &mut out).unwrap();
        assert_eq!(next, Some(14));

        // Simulate overlapping StartingVcn = 12 (2 clusters before expected 14)
        let page2 = build_rpb(12, &[(16, -1), (22, 200)]);
        let done = decode_retrieval_pointers(&page2, 14, false, &mut out).unwrap();
        assert_eq!(done, None);
        assert_eq!(
            out,
            vec![
                MftExtent { lcn: 100, clusters: 10 },
                MftExtent { lcn: -1, clusters: 4 },
                MftExtent { lcn: -1, clusters: 2 },
                MftExtent { lcn: 200, clusters: 6 },
            ]
        );

        // Overlapping non-sparse extent trims LCN forward accurately
        let mut out_trim = Vec::new();
        let overlap_data = build_rpb(5, &[(15, 1000)]);
        assert_eq!(
            decode_retrieval_pointers(&overlap_data, 8, false, &mut out_trim),
            Ok(None)
        );
        assert_eq!(out_trim, vec![MftExtent { lcn: 1003, clusters: 7 }]);
    }
}
