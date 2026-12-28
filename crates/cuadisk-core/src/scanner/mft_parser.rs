use thiserror::Error;

use crate::scanner::win32_walker::filetime_to_unix_secs;
use crate::NodeFlags;

pub const NTFS_FIXUP_STRIDE: usize = 512;

const FRN_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
const MIN_RECORD_HEADER_LEN: usize = 0x2A;
const NTFS31_HEADER_LEN: usize = 0x30;

const FILE_RECORD_FLAG_IN_USE: u16 = 0x0001;
const FILE_RECORD_FLAG_DIR: u16 = 0x0002;

const ATTR_STANDARD_INFORMATION: u32 = 0x10;
const ATTR_FILE_NAME: u32 = 0x30;
const ATTR_DATA: u32 = 0x80;
const ATTR_REPARSE_POINT: u32 = 0xC0;
const ATTR_END: u32 = 0xFFFF_FFFF;

const ATTR_FLAG_COMPRESSED: u16 = 0x0001;
const ATTR_FLAG_SPARSE: u16 = 0x8000;

const NAMESPACE_POSIX: u8 = 0x00;
const NAMESPACE_WIN32: u8 = 0x01;
const NAMESPACE_DOS: u8 = 0x02;
const NAMESPACE_WIN32_AND_DOS: u8 = 0x03;

const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;

const WIN32_ATTR_READONLY: u32 = 0x0000_0001;
const WIN32_ATTR_HIDDEN: u32 = 0x0000_0002;
const WIN32_ATTR_SYSTEM: u32 = 0x0000_0004;
const WIN32_ATTR_DIRECTORY: u32 = 0x0000_0010;
const WIN32_ATTR_ARCHIVE: u32 = 0x0000_0020;
const WIN32_ATTR_SPARSE_FILE: u32 = 0x0000_0200;
const WIN32_ATTR_REPARSE_POINT: u32 = 0x0000_0400;
const WIN32_ATTR_COMPRESSED: u32 = 0x0000_0800;
const WIN32_ATTR_OFFLINE: u32 = 0x0000_1000;
const WIN32_ATTR_RECALL_ON_OPEN: u32 = 0x0008_0000;
const WIN32_ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMftRecord {
    pub frn: u64,
    pub parent_frn: u64,
    pub name: String,
    pub is_dir: bool,
    pub flags: NodeFlags,
    pub logical_size: u64,
    pub allocated_size: u64,
    pub mtime_secs: i64,
    pub ctime_secs: i64,
    pub atime_secs: i64,
    pub links: Vec<(u64, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum MftParseWarning {
    #[error("MFT record has corrupt BAAD magic")]
    BadMagic,
    #[error("MFT record USA fixup mismatch")]
    BadFixup,
    #[error("MFT record truncated or out of bounds")]
    Truncated,
    #[error("MFT record contains invalid attribute header")]
    InvalidAttribute,
}

struct FileNameEntry {
    parent_frn: u64,
    name: String,
    namespace: u8,
    ctime_secs: i64,
    mtime_secs: i64,
    atime_secs: i64,
}

#[inline]
fn read_u16_le(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

#[inline]
fn read_u64_le(buf: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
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

#[inline]
fn read_filetime_secs(buf: &[u8], off: usize) -> i64 {
    filetime_to_unix_secs(read_u32_le(buf, off), read_u32_le(buf, off + 4))
}

fn win32_attrs_to_flags(attrs: u32) -> NodeFlags {
    let mut flags = NodeFlags::empty();
    if attrs & WIN32_ATTR_DIRECTORY != 0 {
        flags |= NodeFlags::DIR;
    }
    if attrs & WIN32_ATTR_REPARSE_POINT != 0 {
        flags |= NodeFlags::REPARSE;
    }
    if attrs & WIN32_ATTR_HIDDEN != 0 {
        flags |= NodeFlags::HIDDEN;
    }
    if attrs & WIN32_ATTR_SYSTEM != 0 {
        flags |= NodeFlags::SYSTEM;
    }
    if attrs & WIN32_ATTR_READONLY != 0 {
        flags |= NodeFlags::READONLY;
    }
    if attrs & WIN32_ATTR_ARCHIVE != 0 {
        flags |= NodeFlags::ARCHIVE;
    }
    if attrs & WIN32_ATTR_COMPRESSED != 0 {
        flags |= NodeFlags::COMPRESSED;
    }
    if attrs & WIN32_ATTR_SPARSE_FILE != 0 {
        flags |= NodeFlags::SPARSE;
    }
    if attrs & (WIN32_ATTR_OFFLINE | WIN32_ATTR_RECALL_ON_OPEN | WIN32_ATTR_RECALL_ON_DATA_ACCESS)
        != 0
    {
        flags |= NodeFlags::CLOUD_OFFLINE;
    }
    flags
}

fn namespace_priority(ns: u8) -> u8 {
    match ns {
        NAMESPACE_WIN32_AND_DOS => 4,
        NAMESPACE_WIN32 => 3,
        NAMESPACE_POSIX => 2,
        NAMESPACE_DOS => 1,
        _ => 0,
    }
}

fn apply_usa_fixup(
    raw: &mut [u8],
    sector_size: usize,
    usa_offset: usize,
    usa_count: usize,
    first_attr_offset: usize,
) -> Result<(), MftParseWarning> {
    if sector_size < 2 || !sector_size.is_multiple_of(2) {
        return Err(MftParseWarning::BadFixup);
    }
    if usa_count < 1 || usa_offset < MIN_RECORD_HEADER_LEN {
        return Err(MftParseWarning::Truncated);
    }
    let usa_bytes = usa_count
        .checked_mul(2)
        .ok_or(MftParseWarning::Truncated)?;
    let usa_end = usa_offset
        .checked_add(usa_bytes)
        .ok_or(MftParseWarning::Truncated)?;
    if usa_end > raw.len() || usa_end > first_attr_offset {
        return Err(MftParseWarning::Truncated);
    }

    let usn = read_u16_le(raw, usa_offset);
    for sector_idx in 1..usa_count {
        let sector_end = sector_idx
            .checked_mul(sector_size)
            .ok_or(MftParseWarning::Truncated)?;
        if sector_end > raw.len() {
            return Err(MftParseWarning::Truncated);
        }
        if read_u16_le(raw, sector_end - 2) != usn {
            return Err(MftParseWarning::BadFixup);
        }
    }

    for sector_idx in 1..usa_count {
        let src = usa_offset + sector_idx * 2;
        let sector_end = sector_idx * sector_size;
        raw[sector_end - 2] = raw[src];
        raw[sector_end - 1] = raw[src + 1];
    }
    Ok(())
}

fn resident_value(attr: &[u8]) -> Result<&[u8], MftParseWarning> {
    if attr.len() < 0x18 {
        return Err(MftParseWarning::Truncated);
    }
    let val_len = read_u32_le(attr, 0x10) as usize;
    let val_off = read_u16_le(attr, 0x14) as usize;
    let val_end = val_off
        .checked_add(val_len)
        .ok_or(MftParseWarning::Truncated)?;
    if val_end > attr.len() {
        return Err(MftParseWarning::Truncated);
    }
    Ok(&attr[val_off..val_end])
}

fn decode_utf16_le(bytes: &[u8]) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.chunks_exact(2) {
        units.push(u16::from_le_bytes([chunk[0], chunk[1]]));
    }
    String::from_utf16_lossy(&units)
}

pub fn parse_mft_record(
    raw: &mut [u8],
    sector_size: usize,
) -> Result<Option<ParsedMftRecord>, MftParseWarning> {
    if raw.len() < 4 {
        return if raw.iter().all(|&b| b == 0) {
            Ok(None)
        } else {
            Err(MftParseWarning::Truncated)
        };
    }
    if &raw[0..4] == b"BAAD" {
        return Err(MftParseWarning::BadMagic);
    }
    if &raw[0..4] != b"FILE" {
        return Ok(None);
    }
    if raw.len() < MIN_RECORD_HEADER_LEN {
        return Err(MftParseWarning::Truncated);
    }

    let record_flags = read_u16_le(raw, 0x16);
    if record_flags & FILE_RECORD_FLAG_IN_USE == 0 {
        return Ok(None);
    }

    let base_record_frn = read_u64_le(raw, 0x20) & FRN_MASK;
    if base_record_frn != 0 {
        return Ok(None);
    }

    let usa_offset = read_u16_le(raw, 0x04) as usize;
    let usa_count = read_u16_le(raw, 0x06) as usize;
    let first_attr_offset = read_u16_le(raw, 0x14) as usize;
    let bytes_used = read_u32_le(raw, 0x18) as usize;

    if first_attr_offset < MIN_RECORD_HEADER_LEN
        || bytes_used < first_attr_offset
        || bytes_used > raw.len()
    {
        return Err(MftParseWarning::Truncated);
    }

    apply_usa_fixup(raw, sector_size, usa_offset, usa_count, first_attr_offset)?;

    let frn = if first_attr_offset >= NTFS31_HEADER_LEN && raw.len() >= NTFS31_HEADER_LEN {
        u64::from(read_u32_le(raw, 0x2C))
    } else {
        0
    };
    let is_dir = record_flags & FILE_RECORD_FLAG_DIR != 0;
    let mut flags = if is_dir {
        NodeFlags::DIR
    } else {
        NodeFlags::empty()
    };

    let mut has_std_info = false;
    let mut ctime_secs = 0i64;
    let mut mtime_secs = 0i64;
    let mut atime_secs = 0i64;

    let mut fn_entries: Vec<FileNameEntry> = Vec::new();

    let mut logical_size = 0u64;
    let mut allocated_size = 0u64;

    let mut offset = first_attr_offset;
    while offset < bytes_used {
        if offset + 4 > bytes_used {
            return Err(MftParseWarning::Truncated);
        }
        let attr_type = read_u32_le(raw, offset);
        if attr_type == ATTR_END {
            break;
        }
        if offset + 8 > bytes_used {
            return Err(MftParseWarning::Truncated);
        }
        let attr_len = read_u32_le(raw, offset + 4) as usize;
        if attr_len < 16 {
            return Err(MftParseWarning::Truncated);
        }
        let attr_end = offset
            .checked_add(attr_len)
            .ok_or(MftParseWarning::Truncated)?;
        if attr_end > bytes_used {
            return Err(MftParseWarning::Truncated);
        }
        let attr = &raw[offset..attr_end];
        let non_resident = attr[0x08];
        let name_len = attr[0x09] as usize;
        let attr_flags = read_u16_le(attr, 0x0C);

        match attr_type {
            ATTR_STANDARD_INFORMATION => {
                if non_resident != 0 {
                    return Err(MftParseWarning::InvalidAttribute);
                }
                let val = resident_value(attr)?;
                if val.len() < 0x24 {
                    return Err(MftParseWarning::Truncated);
                }
                ctime_secs = read_filetime_secs(val, 0x00);
                mtime_secs = read_filetime_secs(val, 0x08);
                atime_secs = read_filetime_secs(val, 0x18);
                flags |= win32_attrs_to_flags(read_u32_le(val, 0x20));
                has_std_info = true;
            }
            ATTR_FILE_NAME => {
                if non_resident != 0 {
                    return Err(MftParseWarning::InvalidAttribute);
                }
                let val = resident_value(attr)?;
                if val.len() < 0x42 {
                    return Err(MftParseWarning::Truncated);
                }
                let name_chars = val[0x40] as usize;
                let namespace = val[0x41];
                let name_end = 0x42usize
                    .checked_add(name_chars.checked_mul(2).ok_or(MftParseWarning::Truncated)?)
                    .ok_or(MftParseWarning::Truncated)?;
                if name_end > val.len() {
                    return Err(MftParseWarning::Truncated);
                }
                let parent_frn = read_u64_le(val, 0x00) & FRN_MASK;
                let name = decode_utf16_le(&val[0x42..name_end]);
                fn_entries.push(FileNameEntry {
                    parent_frn,
                    name,
                    namespace,
                    ctime_secs: read_filetime_secs(val, 0x08),
                    mtime_secs: read_filetime_secs(val, 0x10),
                    atime_secs: read_filetime_secs(val, 0x20),
                });
            }
            ATTR_DATA if name_len == 0 => {
                if attr_flags & ATTR_FLAG_COMPRESSED != 0 {
                    flags |= NodeFlags::COMPRESSED;
                }
                if attr_flags & ATTR_FLAG_SPARSE != 0 {
                    flags |= NodeFlags::SPARSE;
                }
                match non_resident {
                    0 => {
                        let val = resident_value(attr)?;
                        logical_size = val.len() as u64;
                        allocated_size = 0;
                    }
                    1 => {
                        if attr.len() < 0x40 {
                            return Err(MftParseWarning::Truncated);
                        }
                        let lowest_vcn = read_u64_le(attr, 0x10);
                        if lowest_vcn == 0 {
                            let data_runs_off = read_u16_le(attr, 0x20) as usize;
                            let compression_unit = read_u16_le(attr, 0x22);
                            let raw_alloc = read_u64_le(attr, 0x28);
                            let real_size = read_u64_le(attr, 0x30);
                            logical_size = real_size;
                            allocated_size = if compression_unit > 0
                                && data_runs_off >= 0x48
                                && attr.len() >= 0x48
                            {
                                read_u64_le(attr, 0x40)
                            } else {
                                raw_alloc
                            };
                        }
                    }
                    _ => return Err(MftParseWarning::InvalidAttribute),
                }
            }
            ATTR_REPARSE_POINT => {
                flags |= NodeFlags::REPARSE;
                if non_resident == 0 {
                    let val = resident_value(attr)?;
                    if val.len() >= 4 && read_u32_le(val, 0) == IO_REPARSE_TAG_SYMLINK {
                        flags |= NodeFlags::SYMLINK;
                    }
                }
            }
            _ => {}
        }

        offset = attr_end;
    }

    if fn_entries.is_empty() {
        return Ok(None);
    }

    let mut filtered: Vec<&FileNameEntry> = Vec::with_capacity(fn_entries.len());
    for entry in &fn_entries {
        if entry.namespace == NAMESPACE_DOS
            && fn_entries
                .iter()
                .any(|other| other.parent_frn == entry.parent_frn && other.namespace != NAMESPACE_DOS)
        {
            continue;
        }
        filtered.push(entry);
    }

    let primary = filtered
        .iter()
        .copied()
        .max_by_key(|e| namespace_priority(e.namespace))
        .expect("fn_entries is non-empty so at least one entry survives DOS filtering");

    if !has_std_info {
        ctime_secs = primary.ctime_secs;
        mtime_secs = primary.mtime_secs;
        atime_secs = primary.atime_secs;
    }

    let mut links: Vec<(u64, String)> = Vec::with_capacity(filtered.len());
    links.push((primary.parent_frn, primary.name.clone()));
    for entry in filtered {
        if !links
            .iter()
            .any(|(p, n)| *p == entry.parent_frn && n == &entry.name)
        {
            links.push((entry.parent_frn, entry.name.clone()));
        }
    }

    let is_dir_final = is_dir || flags.contains(NodeFlags::DIR);
    if is_dir_final {
        flags |= NodeFlags::DIR;
    }

    Ok(Some(ParsedMftRecord {
        frn,
        parent_frn: primary.parent_frn,
        name: primary.name.clone(),
        is_dir: is_dir_final,
        flags,
        logical_size,
        allocated_size,
        mtime_secs,
        ctime_secs,
        atime_secs,
        links,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECTOR_SIZE: usize = 512;
    const RECORD_SIZE: usize = 1024;
    const ATTR_STD_INFO: u32 = 0x10;
    const ATTR_FILE_NAME: u32 = 0x30;
    const ATTR_DATA: u32 = 0x80;
    const ATTR_REPARSE_POINT: u32 = 0xC0;
    const ATTR_END: u32 = 0xFFFF_FFFF;

    fn write_u16(buf: &mut [u8], off: usize, v: u16) {
        buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn write_u32(buf: &mut [u8], off: usize, v: u32) {
        buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn write_u64(buf: &mut [u8], off: usize, v: u64) {
        buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
    }

    fn unix_to_filetime(unix_secs: i64) -> u64 {
        ((unix_secs + 11_644_473_600) as u64) * 10_000_000
    }

    fn build_resident_attr(attr_type: u32, name_utf16: &[u16], value: &[u8], flags: u16) -> Vec<u8> {
        let name_bytes = name_utf16.len() * 2;
        let val_off = (0x18 + name_bytes + 7) & !7;
        let total_len = (val_off + value.len() + 7) & !7;
        let mut attr = vec![0u8; total_len];
        write_u32(&mut attr, 0x00, attr_type);
        write_u32(&mut attr, 0x04, total_len as u32);
        attr[0x08] = 0; // resident
        attr[0x09] = name_utf16.len() as u8;
        write_u16(&mut attr, 0x0A, 0x18);
        write_u16(&mut attr, 0x0C, flags);
        write_u32(&mut attr, 0x10, value.len() as u32);
        write_u16(&mut attr, 0x14, val_off as u16);
        for (i, ch) in name_utf16.iter().enumerate() {
            write_u16(&mut attr, 0x18 + i * 2, *ch);
        }
        attr[val_off..val_off + value.len()].copy_from_slice(value);
        attr
    }

    fn build_std_info_attr(ctime: i64, mtime: i64, atime: i64, win32_attrs: u32) -> Vec<u8> {
        let mut val = vec![0u8; 48];
        write_u64(&mut val, 0x00, unix_to_filetime(ctime));
        write_u64(&mut val, 0x08, unix_to_filetime(mtime));
        write_u64(&mut val, 0x10, unix_to_filetime(mtime));
        write_u64(&mut val, 0x18, unix_to_filetime(atime));
        write_u32(&mut val, 0x20, win32_attrs);
        build_resident_attr(ATTR_STD_INFO, &[], &val, 0)
    }

    fn build_file_name_attr(parent_frn_with_seq: u64, name: &str, namespace: u8) -> Vec<u8> {
        let utf16: Vec<u16> = name.encode_utf16().collect();
        let mut val = vec![0u8; 0x42 + utf16.len() * 2];
        write_u64(&mut val, 0x00, parent_frn_with_seq);
        val[0x40] = utf16.len() as u8;
        val[0x41] = namespace;
        for (i, ch) in utf16.iter().enumerate() {
            write_u16(&mut val, 0x42 + i * 2, *ch);
        }
        build_resident_attr(ATTR_FILE_NAME, &[], &val, 0)
    }

    fn build_non_resident_data_attr(
        stream_name: &str,
        lowest_vcn: u64,
        real_size: u64,
        allocated_size: u64,
        compression_unit: u16,
        compressed_size: Option<u64>,
        flags: u16,
    ) -> Vec<u8> {
        let name_utf16: Vec<u16> = stream_name.encode_utf16().collect();
        let name_bytes = name_utf16.len() * 2;
        let header_size = if compressed_size.is_some() { 0x48 } else { 0x40 };
        let run_off = (header_size + name_bytes + 7) & !7;
        let total_len = (run_off + 8 + 7) & !7;
        let mut attr = vec![0u8; total_len];
        write_u32(&mut attr, 0x00, ATTR_DATA);
        write_u32(&mut attr, 0x04, total_len as u32);
        attr[0x08] = 1; // non-resident
        attr[0x09] = name_utf16.len() as u8;
        write_u16(&mut attr, 0x0A, header_size as u16);
        write_u16(&mut attr, 0x0C, flags);
        write_u64(&mut attr, 0x10, lowest_vcn);
        write_u16(&mut attr, 0x20, run_off as u16);
        write_u16(&mut attr, 0x22, compression_unit);
        write_u64(&mut attr, 0x28, allocated_size);
        write_u64(&mut attr, 0x30, real_size);
        write_u64(&mut attr, 0x38, real_size);
        if let Some(cs) = compressed_size {
            write_u64(&mut attr, 0x40, cs);
        }
        for (i, ch) in name_utf16.iter().enumerate() {
            write_u16(&mut attr, header_size + i * 2, *ch);
        }
        attr
    }

    fn build_reparse_attr(tag: u32) -> Vec<u8> {
        let mut val = vec![0u8; 8];
        write_u32(&mut val, 0x00, tag);
        build_resident_attr(ATTR_REPARSE_POINT, &[], &val, 0)
    }

    fn finalize_record(
        frn: u32,
        record_flags: u16,
        base_frn: u64,
        attrs: &[Vec<u8>],
        usa_ok: bool,
    ) -> Vec<u8> {
        let mut raw = vec![0u8; RECORD_SIZE];
        raw[0..4].copy_from_slice(b"FILE");
        let usa_offset = 0x30usize;
        let usa_count = 3usize;
        let first_attr_offset = 0x38usize;
        write_u16(&mut raw, 0x04, usa_offset as u16);
        write_u16(&mut raw, 0x06, usa_count as u16);
        write_u16(&mut raw, 0x14, first_attr_offset as u16);
        write_u16(&mut raw, 0x16, record_flags);
        write_u32(&mut raw, 0x1C, RECORD_SIZE as u32);
        write_u64(&mut raw, 0x20, base_frn);
        write_u32(&mut raw, 0x2C, frn);

        let mut cursor = first_attr_offset;
        for attr in attrs {
            raw[cursor..cursor + attr.len()].copy_from_slice(attr);
            cursor += attr.len();
        }
        write_u32(&mut raw, cursor, ATTR_END);
        cursor += 4;
        write_u32(&mut raw, 0x18, cursor as u32);

        let usn: u16 = 0x1234;
        write_u16(&mut raw, usa_offset, usn);
        for sector_idx in 1..usa_count {
            let end = sector_idx * SECTOR_SIZE;
            let orig = u16::from_le_bytes([raw[end - 2], raw[end - 1]]);
            write_u16(&mut raw, usa_offset + sector_idx * 2, orig);
            let marker = if !usa_ok && sector_idx == 2 {
                usn.wrapping_add(1)
            } else {
                usn
            };
            write_u16(&mut raw, end - 2, marker);
        }
        raw
    }

    fn build_synthetic_mft_record(
        frn: u32,
        parent_frn: u64,
        name: &str,
        logical_size: u64,
        allocated_size: u64,
        usa_ok: bool,
    ) -> Vec<u8> {
        let attrs = vec![
            build_std_info_attr(1_700_000_000, 1_700_000_100, 1_700_000_200, 0x20),
            build_file_name_attr(parent_frn, name, 0x01),
            build_non_resident_data_attr("", 0, logical_size, allocated_size, 0, None, 0),
        ];
        finalize_record(frn, 0x0001, 0, &attrs, usa_ok)
    }

    #[test]
    fn parses_valid_file_record_and_skips_corrupt_usa_without_panicking() {
        let mut good =
            build_synthetic_mft_record(42, 5, "video.mkv", 1_048_576, 1_052_672, true);
        let rec = parse_mft_record(&mut good, SECTOR_SIZE).unwrap().unwrap();
        assert_eq!(rec.frn, 42);
        assert_eq!(rec.parent_frn, 5);
        assert_eq!(rec.name, "video.mkv");
        assert_eq!(rec.logical_size, 1_048_576);
        assert_eq!(rec.allocated_size, 1_052_672);
        assert!(!rec.is_dir);
        assert_eq!(rec.ctime_secs, 1_700_000_000);
        assert_eq!(rec.mtime_secs, 1_700_000_100);
        assert_eq!(rec.atime_secs, 1_700_000_200);
        assert!(rec.flags.contains(NodeFlags::ARCHIVE));

        let mut bad_usa =
            build_synthetic_mft_record(43, 5, "corrupt.bin", 100, 100, false);
        assert!(matches!(
            parse_mft_record(&mut bad_usa, SECTOR_SIZE),
            Err(MftParseWarning::BadFixup)
        ));

        let mut zeroed = vec![0u8; RECORD_SIZE];
        assert!(parse_mft_record(&mut zeroed, SECTOR_SIZE).unwrap().is_none());
    }

    #[test]
    fn restores_usa_fixup_bytes_across_sector_boundary() {
        let payload: Vec<u8> = (0u8..200).cycle().take(500).collect();
        let attrs = vec![
            build_std_info_attr(100, 200, 300, 0),
            build_file_name_attr(5, "span.bin", 0x01),
            build_resident_attr(ATTR_DATA, &[], &payload, 0),
        ];
        let mut raw = finalize_record(99, 0x0001, 0, &attrs, true);
        let original_510 = u16::from_le_bytes([raw[0x30 + 2], raw[0x30 + 3]]);
        assert_eq!(u16::from_le_bytes([raw[510], raw[511]]), 0x1234);

        let rec = parse_mft_record(&mut raw, SECTOR_SIZE).unwrap().unwrap();
        assert_eq!(u16::from_le_bytes([raw[510], raw[511]]), original_510);
        assert_eq!(rec.logical_size, 500);
        assert_eq!(rec.allocated_size, 0);
    }

    #[test]
    fn prefers_win32_over_dos_and_collects_hardlink_names() {
        let attrs = vec![
            build_file_name_attr(0x0004_0000_0000_0005, "PROGRA~1.TXT", 0x02),
            build_file_name_attr(0x0004_0000_0000_0005, "Long File Name.txt", 0x01),
            build_file_name_attr(0x0002_0000_0000_000A, "alias-in-other-dir.txt", 0x03),
            build_file_name_attr(0x0004_0000_0000_0005, "posix-same-dir.txt", 0x00),
            build_non_resident_data_attr("", 0, 5000, 8192, 0, None, 0),
        ];
        let mut raw = finalize_record(100, 0x0001, 0, &attrs, true);
        let rec = parse_mft_record(&mut raw, SECTOR_SIZE).unwrap().unwrap();
        assert_eq!(rec.parent_frn, 10);
        assert_eq!(rec.name, "alias-in-other-dir.txt");
        assert_eq!(rec.links.len(), 3);
        assert!(rec.links.contains(&(10, "alias-in-other-dir.txt".into())));
        assert!(rec.links.contains(&(5, "Long File Name.txt".into())));
        assert!(rec.links.contains(&(5, "posix-same-dir.txt".into())));
        assert!(!rec.links.iter().any(|(_, n)| n == "PROGRA~1.TXT"));
    }

    #[test]
    fn keeps_dos_only_filename_when_no_long_name_exists() {
        let attrs = vec![build_file_name_attr(5, "ONLY83.TXT", 0x02)];
        let mut raw = finalize_record(101, 0x0001, 0, &attrs, true);
        let rec = parse_mft_record(&mut raw, SECTOR_SIZE).unwrap().unwrap();
        assert_eq!(rec.name, "ONLY83.TXT");
        assert_eq!(rec.links, vec![(5, "ONLY83.TXT".into())]);
    }

    #[test]
    fn parses_resident_non_resident_compressed_and_ignores_named_data_streams() {
        let res_attrs = vec![
            build_file_name_attr(5, "tiny.txt", 0x01),
            build_resident_attr(ATTR_DATA, &[], b"hello world", 0),
            build_non_resident_data_attr("Zone.Identifier", 0, 99999, 131072, 0, None, 0),
        ];
        let mut res_raw = finalize_record(200, 0x0001, 0, &res_attrs, true);
        let res_rec = parse_mft_record(&mut res_raw, SECTOR_SIZE).unwrap().unwrap();
        assert_eq!(res_rec.logical_size, 11);
        assert_eq!(res_rec.allocated_size, 0);

        let comp_attrs = vec![
            build_file_name_attr(5, "big.log", 0x01),
            build_non_resident_data_attr("", 0, 1_000_000, 1_003_520, 4, Some(122_880), 0x0001),
            build_non_resident_data_attr("", 100, 50, 4096, 0, None, 0),
            build_non_resident_data_attr("ads", 0, 77777, 81920, 0, None, 0),
        ];
        let mut comp_raw = finalize_record(201, 0x0001, 0, &comp_attrs, true);
        let comp_rec = parse_mft_record(&mut comp_raw, SECTOR_SIZE).unwrap().unwrap();
        assert_eq!(comp_rec.logical_size, 1_000_000);
        assert_eq!(comp_rec.allocated_size, 122_880);
        assert!(comp_rec.flags.contains(NodeFlags::COMPRESSED));

        let sparse_attrs = vec![
            build_file_name_attr(5, "vm.vhdx", 0x01),
            build_non_resident_data_attr("", 0, 10_000_000, 10_002_432, 4, Some(65_536), 0x8000),
        ];
        let mut sparse_raw = finalize_record(202, 0x0001, 0, &sparse_attrs, true);
        let sparse_rec = parse_mft_record(&mut sparse_raw, SECTOR_SIZE).unwrap().unwrap();
        assert_eq!(sparse_rec.logical_size, 10_000_000);
        assert_eq!(sparse_rec.allocated_size, 65_536);
        assert!(sparse_rec.flags.contains(NodeFlags::SPARSE));
    }

    #[test]
    fn parses_reparse_symlink_directory_and_std_info_flags() {
        let attrs = vec![
            build_std_info_attr(10, 20, 30, 0x0001 | 0x0002 | 0x0004 | 0x0008_0000),
            build_file_name_attr(5, "link_dir", 0x01),
            build_reparse_attr(0xA000_000C),
        ];
        let mut raw = finalize_record(300, 0x0003, 0, &attrs, true);
        let rec = parse_mft_record(&mut raw, SECTOR_SIZE).unwrap().unwrap();
        assert!(rec.is_dir);
        assert!(rec.flags.contains(NodeFlags::DIR));
        assert!(rec.flags.contains(NodeFlags::READONLY));
        assert!(rec.flags.contains(NodeFlags::HIDDEN));
        assert!(rec.flags.contains(NodeFlags::SYSTEM));
        assert!(rec.flags.contains(NodeFlags::CLOUD_OFFLINE));
        assert!(rec.flags.contains(NodeFlags::REPARSE));
        assert!(rec.flags.contains(NodeFlags::SYMLINK));
    }

    #[test]
    fn skips_unused_extension_bad_magic_and_nameless_records() {
        let mut unused = build_synthetic_mft_record(50, 5, "deleted.txt", 10, 4096, true);
        write_u16(&mut unused, 0x16, 0x0000);
        assert!(parse_mft_record(&mut unused, SECTOR_SIZE).unwrap().is_none());

        let attrs = vec![build_file_name_attr(5, "ext.bin", 0x01)];
        let mut ext = finalize_record(51, 0x0001, 0x0001_0000_0000_002A, &attrs, true);
        assert!(parse_mft_record(&mut ext, SECTOR_SIZE).unwrap().is_none());

        let mut baad = build_synthetic_mft_record(52, 5, "bad.bin", 10, 4096, true);
        baad[0..4].copy_from_slice(b"BAAD");
        assert!(matches!(
            parse_mft_record(&mut baad, SECTOR_SIZE),
            Err(MftParseWarning::BadMagic)
        ));

        let mut nameless = finalize_record(53, 0x0001, 0, &[build_std_info_attr(1, 2, 3, 0)], true);
        assert!(parse_mft_record(&mut nameless, SECTOR_SIZE).unwrap().is_none());
    }

    #[test]
    fn rejects_truncated_and_zero_length_attribute_records_without_panicking() {
        let mut short_buf = vec![b'F', b'I', b'L', b'E', 0, 0, 0, 0];
        assert!(matches!(
            parse_mft_record(&mut short_buf, SECTOR_SIZE),
            Err(MftParseWarning::Truncated)
        ));

        let mut bad_bytes_used = build_synthetic_mft_record(60, 5, "a.bin", 1, 4096, true);
        write_u32(&mut bad_bytes_used, 0x18, 9999);
        assert!(matches!(
            parse_mft_record(&mut bad_bytes_used, SECTOR_SIZE),
            Err(MftParseWarning::Truncated)
        ));

        let mut zero_len_attr = build_synthetic_mft_record(61, 5, "b.bin", 1, 4096, true);
        write_u32(&mut zero_len_attr, 0x38 + 4, 0);
        assert!(matches!(
            parse_mft_record(&mut zero_len_attr, SECTOR_SIZE),
            Err(MftParseWarning::Truncated)
        ));

        let mut bad_usa_bounds = build_synthetic_mft_record(62, 5, "c.bin", 1, 4096, true);
        write_u16(&mut bad_usa_bounds, 0x04, 1020);
        write_u16(&mut bad_usa_bounds, 0x06, 10);
        assert!(matches!(
            parse_mft_record(&mut bad_usa_bounds, SECTOR_SIZE),
            Err(MftParseWarning::Truncated)
        ));
    }

    #[test]
    fn parses_4096_byte_record_using_512_byte_usa_stride() {
        const REC_4K: usize = 4096;
        let payload: Vec<u8> = (0u8..251).cycle().take(3600).collect();
        let attrs = vec![
            build_std_info_attr(100, 200, 300, 0x20),
            build_file_name_attr(5, "four_k.bin", 0x01),
            build_resident_attr(ATTR_DATA, &[], &payload, 0),
        ];
        let mut raw = vec![0u8; REC_4K];
        raw[0..4].copy_from_slice(b"FILE");
        let usa_offset = 0x30usize;
        let usa_count = 1 + REC_4K / NTFS_FIXUP_STRIDE; // 9 words
        let first_attr_offset = 0x48usize;
        write_u16(&mut raw, 0x04, usa_offset as u16);
        write_u16(&mut raw, 0x06, usa_count as u16);
        write_u16(&mut raw, 0x14, first_attr_offset as u16);
        write_u16(&mut raw, 0x16, 0x0001);
        write_u32(&mut raw, 0x1C, REC_4K as u32);
        write_u32(&mut raw, 0x2C, 777);

        let mut cursor = first_attr_offset;
        for attr in &attrs {
            raw[cursor..cursor + attr.len()].copy_from_slice(attr);
            cursor += attr.len();
        }
        write_u32(&mut raw, cursor, ATTR_END);
        cursor += 4;
        write_u32(&mut raw, 0x18, cursor as u32);

        let usn: u16 = 0x5A5A;
        write_u16(&mut raw, usa_offset, usn);
        let mut expected_trailers = Vec::new();
        for sector_idx in 1..usa_count {
            let end = sector_idx * NTFS_FIXUP_STRIDE;
            let orig = u16::from_le_bytes([raw[end - 2], raw[end - 1]]);
            expected_trailers.push((end, orig));
            write_u16(&mut raw, usa_offset + sector_idx * 2, orig);
            write_u16(&mut raw, end - 2, usn);
        }

        let rec = parse_mft_record(&mut raw, NTFS_FIXUP_STRIDE).unwrap().unwrap();
        assert_eq!(rec.frn, 777);
        assert_eq!(rec.name, "four_k.bin");
        assert_eq!(rec.logical_size, 3600);
        for (end, orig) in expected_trailers {
            assert_eq!(u16::from_le_bytes([raw[end - 2], raw[end - 1]]), orig);
        }
    }
}
