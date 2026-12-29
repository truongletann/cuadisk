use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::RwLock;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::query::SizeMode;
use crate::scanner::ScanCancelToken;
use crate::store::{NodeFlags, NodeId, ScanStore};
use crate::{CoreError, CoreResult};

const OWNER_SAMPLE_LIMIT: usize = 1000;
const PROGRESS_INTERVAL: usize = 64;
pub(crate) const ACCESS_DENIED_OWNER: &str = "(Access Denied)";
pub(crate) const UNKNOWN_OWNER: &str = "(Unknown)";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerProgress {
    pub processed: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerBucketDto {
    pub owner: String,
    pub logical_size: u64,
    pub allocated_size: u64,
    pub file_count: u32,
    pub percent: f32,
    pub sample_node_ids: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerCandidate {
    pub node_id: NodeId,
    pub path: String,
    pub logical_size: u64,
    pub allocated_size: u64,
}

pub struct SidOwnerCache {
    #[cfg(not(unix))]
    cache: RwLock<HashMap<Vec<u8>, String>>,
    #[cfg(unix)]
    uid_cache: RwLock<HashMap<u32, String>>,
    lookup_count: AtomicUsize,
}

impl Default for SidOwnerCache {
    fn default() -> Self {
        Self::new()
    }
}

impl SidOwnerCache {
    pub fn new() -> Self {
        Self {
            #[cfg(not(unix))]
            cache: RwLock::new(HashMap::new()),
            #[cfg(unix)]
            uid_cache: RwLock::new(HashMap::new()),
            lookup_count: AtomicUsize::new(0),
        }
    }

    pub fn lookup_count(&self) -> usize {
        self.lookup_count.load(Ordering::Relaxed)
    }

    pub fn cache_len(&self) -> usize {
        #[cfg(not(unix))]
        {
            self.cache
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .len()
        }
        #[cfg(unix)]
        {
            self.uid_cache
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .len()
        }
    }

    pub fn resolve_path(&self, path: &Path) -> String {
        #[cfg(windows)]
        {
            self.resolve_path_windows(path)
        }
        #[cfg(unix)]
        {
            crate::platform::posix_common::resolve_uid_owner(
                path,
                &self.uid_cache,
                &self.lookup_count,
            )
        }
        #[cfg(not(any(windows, unix)))]
        {
            let _ = path;
            UNKNOWN_OWNER.to_owned()
        }
    }

    #[cfg(windows)]
    fn resolve_path_windows(&self, path: &Path) -> String {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{
            LocalFree, ERROR_ACCESS_DENIED, ERROR_SUCCESS, HLOCAL,
        };
        use windows::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
        use windows::Win32::Security::{
            CopySid, GetLengthSid, IsValidSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
            PSID,
        };

        use crate::scanner::to_extended_path;

        struct LocalAllocGuard(*mut std::ffi::c_void);
        impl Drop for LocalAllocGuard {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    unsafe {
                        let _ = LocalFree(Some(HLOCAL(self.0)));
                    }
                }
            }
        }

        let ext = to_extended_path(path);
        let wide: Vec<u16> = ext.as_os_str().encode_wide().chain(Some(0)).collect();

        let mut owner_sid = PSID::default();
        let mut sd = PSECURITY_DESCRIPTOR::default();

        let status = unsafe {
            GetNamedSecurityInfoW(
                PCWSTR(wide.as_ptr()),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION,
                Some(&mut owner_sid),
                None,
                None,
                None,
                &mut sd,
            )
        };
        let _sd_guard = LocalAllocGuard(sd.0);

        if status != ERROR_SUCCESS {
            if status == ERROR_ACCESS_DENIED {
                return ACCESS_DENIED_OWNER.to_owned();
            }
            return UNKNOWN_OWNER.to_owned();
        }

        if owner_sid.is_invalid() || unsafe { !IsValidSid(owner_sid).as_bool() } {
            return UNKNOWN_OWNER.to_owned();
        }

        let sid_len = unsafe { GetLengthSid(owner_sid) } as usize;
        if sid_len == 0 {
            return UNKNOWN_OWNER.to_owned();
        }

        let mut sid_bytes = vec![0u8; sid_len];
        let copied = unsafe { CopySid(sid_len as u32, PSID(sid_bytes.as_mut_ptr().cast()), owner_sid) };
        if copied.is_err() {
            return UNKNOWN_OWNER.to_owned();
        }
        drop(_sd_guard);

        if let Some(cached) = self
            .cache
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&sid_bytes)
            .cloned()
        {
            return cached;
        }

        let mut write_guard = self.cache.write().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = write_guard.get(&sid_bytes) {
            return cached.clone();
        }

        self.lookup_count.fetch_add(1, Ordering::Relaxed);
        let resolved = lookup_sid_name(&sid_bytes);
        write_guard.insert(sid_bytes, resolved.clone());
        resolved
    }
}

#[cfg(windows)]
fn lookup_sid_name(sid_bytes: &[u8]) -> String {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        GetLastError, LocalFree, ERROR_INSUFFICIENT_BUFFER, HLOCAL,
    };
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{LookupAccountSidW, PSID, SID_NAME_USE};

    struct LocalStrGuard(PWSTR);
    impl Drop for LocalStrGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = LocalFree(Some(HLOCAL(self.0.0.cast())));
                }
            }
        }
    }

    let psid = PSID(sid_bytes.as_ptr() as *mut std::ffi::c_void);
    let mut name_buf = vec![0u16; 256];
    let mut domain_buf = vec![0u16; 256];
    let mut name_len = name_buf.len() as u32;
    let mut domain_len = domain_buf.len() as u32;
    let mut sid_use = SID_NAME_USE::default();

    let mut ok = unsafe {
        LookupAccountSidW(
            PCWSTR::null(),
            psid,
            Some(PWSTR(name_buf.as_mut_ptr())),
            &mut name_len,
            Some(PWSTR(domain_buf.as_mut_ptr())),
            &mut domain_len,
            &mut sid_use,
        )
    };

    if ok.is_err() && unsafe { GetLastError() } == ERROR_INSUFFICIENT_BUFFER {
        name_buf.resize(name_len as usize, 0);
        domain_buf.resize(domain_len as usize, 0);
        ok = unsafe {
            LookupAccountSidW(
                PCWSTR::null(),
                psid,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                Some(PWSTR(domain_buf.as_mut_ptr())),
                &mut domain_len,
                &mut sid_use,
            )
        };
    }

    if ok.is_ok() {
        let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let domain = String::from_utf16_lossy(&domain_buf[..domain_len as usize]);
        if !name.is_empty() {
            return if domain.is_empty() {
                name
            } else {
                format!("{domain}\\{name}")
            };
        }
    }

    let mut sid_pwstr = PWSTR::null();
    if unsafe { ConvertSidToStringSidW(psid, &mut sid_pwstr) }.is_ok() && !sid_pwstr.is_null() {
        let _guard = LocalStrGuard(sid_pwstr);
        let mut len = 0usize;
        unsafe {
            while *sid_pwstr.0.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(sid_pwstr.0, len);
            let s = String::from_utf16_lossy(slice);
            if !s.is_empty() {
                return s;
            }
        }
    }

    UNKNOWN_OWNER.to_owned()
}

pub fn collect_owner_candidates(store: &ScanStore, scope: NodeId) -> Vec<OwnerCandidate> {
    if scope.is_none() || scope.index() >= store.len() || !store.is_node_visible(scope) {
        return Vec::new();
    }

    let skip_flags = NodeFlags::REPARSE | NodeFlags::SYMLINK | NodeFlags::TOMBSTONED;
    let mut candidates = Vec::new();
    let mut stack = vec![scope];

    while let Some(id) = stack.pop() {
        if !store.is_node_visible(id) {
            continue;
        }
        let node = store.node(id);
        if node.flags.intersects(skip_flags) {
            continue;
        }
        if node.is_dir() {
            for child in store.children_of(id) {
                stack.push(child);
            }
            continue;
        }

        let path = store.node_path(id);
        if path.is_empty() {
            continue;
        }
        candidates.push(OwnerCandidate {
            node_id: id,
            path,
            logical_size: node.logical_size,
            allocated_size: node.allocated_size,
        });
    }

    candidates
}

#[inline]
fn active_size(mode: SizeMode, logical: u64, allocated: u64) -> u64 {
    match mode {
        SizeMode::Logical => logical,
        SizeMode::Allocated => allocated,
    }
}

pub fn scan_owners_from_candidates(
    candidates: Vec<OwnerCandidate>,
    size_mode: SizeMode,
    cancel: &ScanCancelToken,
    on_progress: impl Fn(OwnerProgress) + Sync,
) -> CoreResult<Vec<OwnerBucketDto>> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let total = candidates.len();
    if total == 0 {
        on_progress(OwnerProgress {
            processed: 0,
            total: 0,
        });
        return Ok(Vec::new());
    }

    let resolver = SidOwnerCache::new();
    let done = AtomicUsize::new(0);

    let resolved: Vec<Option<(String, u32, u64, u64)>> = candidates
        .into_par_iter()
        .map(|cand| {
            if cancel.is_cancelled() {
                return None;
            }
            let owner = resolver.resolve_path(Path::new(&cand.path));
            let processed = done.fetch_add(1, Ordering::Relaxed) + 1;
            if processed == 1 || processed == total || processed % PROGRESS_INTERVAL == 0 {
                on_progress(OwnerProgress { processed, total });
            }
            Some((owner, cand.node_id.0, cand.logical_size, cand.allocated_size))
        })
        .collect();

    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    struct OwnerAgg {
        logical_size: u64,
        allocated_size: u64,
        file_count: u32,
        samples: Vec<(u64, u32)>,
    }

    let mut map: HashMap<String, OwnerAgg> = HashMap::new();
    let mut total_active_bytes: u64 = 0;

    for (owner, node_id, logical, allocated) in resolved.into_iter().flatten() {
        let active = active_size(size_mode, logical, allocated);
        total_active_bytes = total_active_bytes.saturating_add(active);

        let agg = map.entry(owner).or_insert_with(|| OwnerAgg {
            logical_size: 0,
            allocated_size: 0,
            file_count: 0,
            samples: Vec::new(),
        });
        agg.logical_size = agg.logical_size.saturating_add(logical);
        agg.allocated_size = agg.allocated_size.saturating_add(allocated);
        agg.file_count = agg.file_count.saturating_add(1);
        agg.samples.push((active, node_id));
    }

    let mut buckets: Vec<OwnerBucketDto> = map
        .into_iter()
        .map(|(owner, mut agg)| {
            agg.samples
                .sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            agg.samples.truncate(OWNER_SAMPLE_LIMIT);
            let sample_node_ids = agg.samples.into_iter().map(|(_, id)| id).collect();
            let bucket_active = active_size(size_mode, agg.logical_size, agg.allocated_size);
            let percent = if total_active_bytes == 0 {
                0.0
            } else {
                ((bucket_active as f64 / total_active_bytes as f64) * 100.0).clamp(0.0, 100.0)
                    as f32
            };
            OwnerBucketDto {
                owner,
                logical_size: agg.logical_size,
                allocated_size: agg.allocated_size,
                file_count: agg.file_count,
                percent,
                sample_node_ids,
            }
        })
        .collect();

    buckets.sort_by(|a, b| {
        let sa = active_size(size_mode, a.logical_size, a.allocated_size);
        let sb = active_size(size_mode, b.logical_size, b.allocated_size);
        sb.cmp(&sa)
            .then_with(|| b.file_count.cmp(&a.file_count))
            .then_with(|| a.owner.cmp(&b.owner))
    });

    Ok(buckets)
}

pub fn scan_owners(
    store: &ScanStore,
    scope: NodeId,
    cancel: &ScanCancelToken,
    on_progress: impl Fn(OwnerProgress) + Sync,
) -> CoreResult<Vec<OwnerBucketDto>> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let candidates = collect_owner_candidates(store, scope);
    scan_owners_from_candidates(candidates, SizeMode::Logical, cancel, on_progress)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scanner::{scan_targets, ScanOptions};

    #[test]
    fn resolves_current_windows_user_as_owner_of_temp_file() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("owned.txt"), b"hello").unwrap();
        let store = scan_targets(
            &ScanOptions {
                targets: vec![tmp.path().to_string_lossy().into()],
                prefer_mft: false,
                exclude_patterns: vec![],
            },
            &ScanCancelToken::new(),
            |_| {},
        )
        .unwrap();
        let buckets = scan_owners(&store, store.root_id(), &ScanCancelToken::new(), |_| {}).unwrap();
        assert_eq!(buckets.len(), 1);
        assert!(!buckets[0].owner.is_empty());
        assert!(!buckets[0].owner.contains('\0'));
        assert_ne!(buckets[0].owner, UNKNOWN_OWNER);
        assert_eq!(buckets[0].file_count, 1);
        assert_eq!(buckets[0].logical_size, 5);
        assert_eq!(buckets[0].sample_node_ids.len(), 1);
        assert!((buckets[0].percent - 100.0).abs() < 0.01);
    }

    #[test]
    fn scan_owners_respects_cancel_token() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.txt"), b"123").unwrap();
        let store = scan_targets(
            &ScanOptions {
                targets: vec![tmp.path().to_string_lossy().into()],
                prefer_mft: false,
                exclude_patterns: vec![],
            },
            &ScanCancelToken::new(),
            |_| {},
        )
        .unwrap();
        let cancel = ScanCancelToken::new();
        cancel.cancel();
        let err = scan_owners(&store, store.root_id(), &cancel, |_| {}).unwrap_err();
        assert!(matches!(err, CoreError::Cancelled));
    }

    #[test]
    fn sid_cache_resolves_multiple_files_with_single_lookup() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..8 {
            std::fs::write(tmp.path().join(format!("file_{i}.txt")), b"payload").unwrap();
        }
        let store = scan_targets(
            &ScanOptions {
                targets: vec![tmp.path().to_string_lossy().into()],
                prefer_mft: false,
                exclude_patterns: vec![],
            },
            &ScanCancelToken::new(),
            |_| {},
        )
        .unwrap();
        let candidates = collect_owner_candidates(&store, store.root_id());
        assert_eq!(candidates.len(), 8);

        let resolver = SidOwnerCache::new();
        let mut resolved = Vec::new();
        for cand in &candidates {
            resolved.push(resolver.resolve_path(Path::new(&cand.path)));
        }
        assert_eq!(resolved.len(), 8);
        assert!(resolved.iter().all(|name| name == &resolved[0]));
        assert_eq!(resolver.lookup_count(), 1);
        assert_eq!(resolver.cache_len(), 1);
    }

    #[test]
    fn owner_sample_node_ids_sorted_descending_by_size() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("small.txt"), b"a").unwrap();
        std::fs::write(tmp.path().join("large.txt"), b"abcdefghij").unwrap();
        let store = scan_targets(
            &ScanOptions {
                targets: vec![tmp.path().to_string_lossy().into()],
                prefer_mft: false,
                exclude_patterns: vec![],
            },
            &ScanCancelToken::new(),
            |_| {},
        )
        .unwrap();
        let buckets = scan_owners(&store, store.root_id(), &ScanCancelToken::new(), |_| {}).unwrap();
        assert_eq!(buckets.len(), 1);
        assert_eq!(buckets[0].file_count, 2);
        assert_eq!(buckets[0].logical_size, 11);
        assert_eq!(buckets[0].sample_node_ids.len(), 2);
        let first_id = NodeId(buckets[0].sample_node_ids[0]);
        assert_eq!(store.name(first_id), "large.txt");
    }
}
