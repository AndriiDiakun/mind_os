use alloc::vec::Vec;
use crate::kernel::fs::FsError;
use super::attr;
use super::record;

#[derive(Clone, Debug)]
pub struct IndexEntry {
    pub record: u64,
    pub sequence: u16,
    pub parent: u64,
    pub name: Vec<u16>,
    pub size: u64,
    pub flags: u32,
    pub namespace: u8,
}

pub fn parse_root(value: &[u8]) -> Result<Vec<IndexEntry>, FsError> {
    if value.len() < 0x20 {
        return Err(FsError::Corrupt);
    }
    let entries_offset = u32::from_le_bytes(value[0x10..0x14].try_into().unwrap()) as usize;
    let index_length = u32::from_le_bytes(value[0x14..0x18].try_into().unwrap()) as usize;
    let start = 0x10usize
        .checked_add(entries_offset)
        .ok_or(FsError::Corrupt)?;
    let end = 0x10usize
        .checked_add(index_length)
        .ok_or(FsError::Corrupt)?;
    if start > end || end > value.len() {
        return Err(FsError::Corrupt);
    }
    parse_entries(value, start, end)
}

pub fn parse_block(buf: &mut [u8], sector_size: u32) -> Result<Vec<IndexEntry>, FsError> {
    if buf.len() < 0x28 || &buf[0..4] != b"INDX" {
        return Err(FsError::Corrupt);
    }
    record::apply_fixup(buf, sector_size)?;
    let entries_offset = u32::from_le_bytes(buf[0x18..0x1C].try_into().unwrap()) as usize;
    let index_length = u32::from_le_bytes(buf[0x1C..0x20].try_into().unwrap()) as usize;
    let start = 0x18usize
        .checked_add(entries_offset)
        .ok_or(FsError::Corrupt)?;
    let end = 0x18usize
        .checked_add(index_length)
        .ok_or(FsError::Corrupt)?;
    if start > end || end > buf.len() {
        return Err(FsError::Corrupt);
    }
    parse_entries(buf, start, end)
}

fn parse_entries(buf: &[u8], mut pos: usize, end: usize) -> Result<Vec<IndexEntry>, FsError> {
    let mut entries = Vec::new();
    while pos + 16 <= end {
        let file_ref = u64::from_le_bytes(buf[pos..pos + 8].try_into().unwrap());
        let entry_len = u16::from_le_bytes([buf[pos + 8], buf[pos + 9]]) as usize;
        let key_len = u16::from_le_bytes([buf[pos + 10], buf[pos + 11]]) as usize;
        let flags = u16::from_le_bytes([buf[pos + 12], buf[pos + 13]]);
        if entry_len < 16 || pos + entry_len > end {
            return Err(FsError::Corrupt);
        }
        if flags & 0x02 != 0 {
            break;
        }
        if key_len >= 66 && pos + 16 + key_len <= end {
            let key = &buf[pos + 16..pos + 16 + key_len];
            let file_name = attr::parse_file_name(key)?;
            entries.push(IndexEntry {
                record: file_ref & 0x0000_FFFF_FFFF_FFFF,
                sequence: (file_ref >> 48) as u16,
                parent: file_name.parent & 0x0000_FFFF_FFFF_FFFF,
                name: file_name.name,
                size: file_name.size,
                flags: file_name.flags,
                namespace: file_name.namespace,
            });
        }
        pos += entry_len;
    }
    Ok(entries)
}
