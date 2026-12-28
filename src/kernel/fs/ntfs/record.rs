use alloc::vec::Vec;
use crate::kernel::fs::FsError;
use super::runlist::{self, Run, MAX_RUNS_PER_RECORD};

pub const ATTR_DATA: u32 = 0x80;
pub const ATTR_VOLUME_NAME: u32 = 0x60;
pub const ATTR_ATTRIBUTE_LIST: u32 = 0x20;
pub const ATTR_INDEX_ROOT: u32 = 0x90;
pub const ATTR_INDEX_ALLOCATION: u32 = 0xA0;
pub const ATTR_END: u32 = 0xFFFF_FFFF;

pub const RECORD_FLAG_IN_USE: u16 = 0x0001;
pub const RECORD_FLAG_DIRECTORY: u16 = 0x0002;

#[derive(Clone, Debug)]
pub struct NonResident {
    pub runs: Vec<Run>,
    pub lowest_vcn: u64,
    pub data_size: u64,
    pub initialized_size: u64,
}

#[derive(Clone, Debug)]
pub struct Attribute {
    pub kind: u32,
    pub name: Vec<u16>,
    pub resident: Option<Vec<u8>>,
    pub non_resident: Option<NonResident>,
}

#[derive(Clone, Debug)]
pub struct FileRecord {
    pub sequence: u16,
    pub flags: u16,
    pub base_ref: u64,
    pub attrs: Vec<Attribute>,
}

impl FileRecord {
    pub fn is_dir(&self) -> bool {
        self.flags & RECORD_FLAG_DIRECTORY != 0
    }

    pub fn is_in_use(&self) -> bool {
        self.flags & RECORD_FLAG_IN_USE != 0
    }
}

pub fn apply_fixup(buf: &mut [u8], sector_size: u32) -> Result<(), FsError> {
    if sector_size < 512 || buf.len() < 8 || buf.len() % sector_size as usize != 0 {
        return Err(FsError::Corrupt);
    }
    let usa_offset = u16::from_le_bytes([buf[4], buf[5]]) as usize;
    let usa_count = u16::from_le_bytes([buf[6], buf[7]]) as usize;
    if usa_count != 1 + buf.len() / sector_size as usize {
        return Err(FsError::Corrupt);
    }
    if usa_offset + usa_count * 2 > buf.len() {
        return Err(FsError::Corrupt);
    }
    let usn = u16::from_le_bytes([buf[usa_offset], buf[usa_offset + 1]]);
    for index in 1..usa_count {
        let end = index * sector_size as usize;
        let slot = end - 2;
        if u16::from_le_bytes([buf[slot], buf[slot + 1]]) != usn {
            return Err(FsError::Corrupt);
        }
        let replacement = u16::from_le_bytes([
            buf[usa_offset + index * 2],
            buf[usa_offset + index * 2 + 1],
        ]);
        buf[slot..slot + 2].copy_from_slice(&replacement.to_le_bytes());
    }
    Ok(())
}

pub fn parse(buf: &mut [u8], sector_size: u32) -> Result<FileRecord, FsError> {
    if buf.len() < 48 || &buf[0..4] != b"FILE" {
        return Err(FsError::Corrupt);
    }
    apply_fixup(buf, sector_size)?;
    let sequence = u16::from_le_bytes([buf[16], buf[17]]);
    let attrs_offset = u16::from_le_bytes([buf[20], buf[21]]) as usize;
    let flags = u16::from_le_bytes([buf[22], buf[23]]);
    let used_size = u32::from_le_bytes([buf[24], buf[25], buf[26], buf[27]]) as usize;
    let base_ref = u64::from_le_bytes(buf[32..40].try_into().unwrap());
    if attrs_offset < 24 || used_size > buf.len() || attrs_offset >= used_size {
        return Err(FsError::Corrupt);
    }
    let mut attrs = Vec::new();
    let mut total_runs = 0usize;
    let mut pos = attrs_offset;
    while pos + 8 <= used_size {
        let kind = u32::from_le_bytes(buf[pos..pos + 4].try_into().unwrap());
        if kind == ATTR_END {
            break;
        }
        let length = u32::from_le_bytes(buf[pos + 4..pos + 8].try_into().unwrap()) as usize;
        if length < 24 || pos + length > used_size {
            return Err(FsError::Corrupt);
        }
        let non_resident = buf[pos + 8];
        let name_len = buf[pos + 9] as usize;
        let name_offset = u16::from_le_bytes([buf[pos + 10], buf[pos + 11]]) as usize;
        let mut name = Vec::new();
        if name_len > 0 {
            name.try_reserve_exact(name_len)
                .map_err(|_| FsError::BufferTooSmall)?;
            if name_offset + name_len * 2 > length {
                return Err(FsError::Corrupt);
            }
            for unit in 0..name_len {
                let at = pos + name_offset + unit * 2;
                name.push(u16::from_le_bytes([buf[at], buf[at + 1]]));
            }
        }
        if non_resident == 0 {
            if length < 24 {
                return Err(FsError::Corrupt);
            }
            let value_len = u32::from_le_bytes(buf[pos + 16..pos + 20].try_into().unwrap()) as usize;
            let value_offset = u16::from_le_bytes([buf[pos + 20], buf[pos + 21]]) as usize;
            if value_offset + value_len > length {
                return Err(FsError::Corrupt);
            }
            let mut value = Vec::new();
            value
                .try_reserve_exact(value_len)
                .map_err(|_| FsError::BufferTooSmall)?;
            value.extend_from_slice(&buf[pos + value_offset..pos + value_offset + value_len]);
            if attrs.try_reserve(1).is_err() {
                return Err(FsError::BufferTooSmall);
            }
            attrs.push(Attribute {
                kind,
                name,
                resident: Some(value),
                non_resident: None,
            });
        } else if non_resident == 1 {
            if length < 64 {
                return Err(FsError::Corrupt);
            }
            let lowest_vcn = u64::from_le_bytes(buf[pos + 16..pos + 24].try_into().unwrap());
            let highest_vcn = u64::from_le_bytes(buf[pos + 24..pos + 32].try_into().unwrap());
            if highest_vcn < lowest_vcn {
                return Err(FsError::Corrupt);
            }
            let mapping_offset =
                u16::from_le_bytes([buf[pos + 32], buf[pos + 33]]) as usize;
            if mapping_offset >= length {
                return Err(FsError::Corrupt);
            }
            let runs = runlist::parse(&buf[pos + mapping_offset..pos + length], lowest_vcn)?;
            total_runs = total_runs
                .checked_add(runs.len())
                .ok_or(FsError::BufferTooSmall)?;
            if total_runs > MAX_RUNS_PER_RECORD {
                return Err(FsError::BufferTooSmall);
            }
            let data_size = u64::from_le_bytes(buf[pos + 48..pos + 56].try_into().unwrap());
            let initialized_size =
                u64::from_le_bytes(buf[pos + 56..pos + 64].try_into().unwrap());
            if attrs.try_reserve(1).is_err() {
                return Err(FsError::BufferTooSmall);
            }
            attrs.push(Attribute {
                kind,
                name,
                resident: None,
                non_resident: Some(NonResident {
                    runs,
                    lowest_vcn,
                    data_size,
                    initialized_size,
                }),
            });
        } else {
            return Err(FsError::Corrupt);
        }
        pos += length;
    }
    Ok(FileRecord {
        sequence,
        flags,
        base_ref,
        attrs,
    })
}
