use alloc::vec::Vec;
use crate::kernel::fs::FsError;
use super::record::{
    Attribute, FileRecord, NonResident, ATTR_DATA, ATTR_INDEX_ALLOCATION, ATTR_INDEX_ROOT,
};
use super::runlist::Run;

const LIST_HEADER: usize = 26;
const MAX_LIST_ENTRIES: usize = 1024;
pub(super) const MAX_MERGED_RUNS: usize = 8192;

#[derive(Clone, Debug)]
pub struct ListEntry {
    pub kind: u32,
    pub name: Vec<u16>,
    pub lowest_vcn: u64,
    pub record: u64,
    pub sequence: u16,
}

#[derive(Clone, Debug)]
pub struct FileName {
    pub parent: u64,
    pub size: u64,
    pub flags: u32,
    pub namespace: u8,
    pub name: Vec<u16>,
}

pub fn parse_list(bytes: &[u8]) -> Result<Vec<ListEntry>, FsError> {
    let mut entries = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        if entries.len() >= MAX_LIST_ENTRIES {
            return Err(FsError::BufferTooSmall);
        }
        let remaining = bytes.len() - pos;
        if remaining < LIST_HEADER {
            return Err(FsError::Corrupt);
        }
        let kind = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap());
        let length = u16::from_le_bytes([bytes[pos + 4], bytes[pos + 5]]) as usize;
        if length < LIST_HEADER || length > remaining {
            return Err(FsError::Corrupt);
        }
        let name_len = bytes[pos + 6] as usize;
        let name_offset = bytes[pos + 7] as usize;
        let name = if name_len == 0 {
            Vec::new()
        } else {
            let name_bytes = name_len.checked_mul(2).ok_or(FsError::Corrupt)?;
            let name_end = name_offset.checked_add(name_bytes).ok_or(FsError::Corrupt)?;
            if name_offset < LIST_HEADER || name_end > length {
                return Err(FsError::Corrupt);
            }
            let mut units = Vec::new();
            units
                .try_reserve_exact(name_len)
                .map_err(|_| FsError::BufferTooSmall)?;
            for index in 0..name_len {
                let at = pos + name_offset + index * 2;
                units.push(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
            }
            units
        };
        let lowest_vcn = u64::from_le_bytes(bytes[pos + 8..pos + 16].try_into().unwrap());
        let reference = u64::from_le_bytes(bytes[pos + 16..pos + 24].try_into().unwrap());
        if entries.try_reserve(1).is_err() {
            return Err(FsError::BufferTooSmall);
        }
        entries.push(ListEntry {
            kind,
            name,
            lowest_vcn,
            record: reference & 0x0000_FFFF_FFFF_FFFF,
            sequence: (reference >> 48) as u16,
        });
        pos += length;
    }
    Ok(entries)
}

pub fn merge_segments(segments: &[Attribute], cluster_size: u32) -> Result<Attribute, FsError> {
    if segments.is_empty() || cluster_size == 0 {
        return Err(FsError::Corrupt);
    }
    let mut resident: Option<Vec<u8>> = None;
    let mut non_resident: Vec<&NonResident> = Vec::new();
    non_resident
        .try_reserve_exact(segments.len())
        .map_err(|_| FsError::BufferTooSmall)?;
    for attr in segments {
        if attr.kind != ATTR_DATA || !attr.name.is_empty() {
            return Err(FsError::Corrupt);
        }
        match (&attr.resident, &attr.non_resident) {
            (Some(value), None) => {
                if resident.is_some() || !non_resident.is_empty() {
                    return Err(FsError::Corrupt);
                }
                let mut copy = Vec::new();
                copy.try_reserve_exact(value.len())
                    .map_err(|_| FsError::BufferTooSmall)?;
                copy.extend_from_slice(value);
                resident = Some(copy);
            }
            (None, Some(data)) => {
                if resident.is_some() {
                    return Err(FsError::Corrupt);
                }
                non_resident.push(data);
            }
            _ => return Err(FsError::Corrupt),
        }
    }
    if let Some(value) = resident {
        return Ok(Attribute {
            kind: ATTR_DATA,
            name: Vec::new(),
            resident: Some(value),
            non_resident: None,
        });
    }
    non_resident.sort_by_key(|segment| segment.lowest_vcn);
    if non_resident[0].lowest_vcn != 0 {
        return Err(FsError::Corrupt);
    }
    let data_size = non_resident[0].data_size;
    let initialized_size = non_resident[0].initialized_size;
    if initialized_size > data_size {
        return Err(FsError::Corrupt);
    }
    let mut total_runs = 0usize;
    for segment in &non_resident {
        total_runs = total_runs
            .checked_add(segment.runs.len())
            .ok_or(FsError::BufferTooSmall)?;
    }
    if total_runs > MAX_MERGED_RUNS {
        return Err(FsError::BufferTooSmall);
    }
    let mut runs: Vec<Run> = Vec::new();
    runs.try_reserve_exact(total_runs)
        .map_err(|_| FsError::BufferTooSmall)?;
    let mut expected_vcn = 0u64;
    for segment in non_resident {
        if segment.lowest_vcn != expected_vcn {
            return Err(FsError::Corrupt);
        }
        for run in &segment.runs {
            if run.clusters == 0 || run.vcn != expected_vcn {
                return Err(FsError::Corrupt);
            }
            if runs.len() >= MAX_MERGED_RUNS {
                return Err(FsError::BufferTooSmall);
            }
            runs.push(*run);
            expected_vcn = expected_vcn.checked_add(run.clusters).ok_or(FsError::Corrupt)?;
        }
    }
    let total_bytes = expected_vcn
        .checked_mul(cluster_size as u64)
        .ok_or(FsError::Corrupt)?;
    if data_size > total_bytes {
        return Err(FsError::Corrupt);
    }
    Ok(Attribute {
        kind: ATTR_DATA,
        name: Vec::new(),
        resident: None,
        non_resident: Some(NonResident {
            runs,
            lowest_vcn: 0,
            data_size,
            initialized_size,
        }),
    })
}

pub fn parse_file_name(bytes: &[u8]) -> Result<FileName, FsError> {
    if bytes.len() < 66 {
        return Err(FsError::Corrupt);
    }
    let name_len = bytes[64] as usize;
    if 66 + name_len * 2 > bytes.len() {
        return Err(FsError::Corrupt);
    }
    let parent = u64::from_le_bytes(bytes[0..8].try_into().unwrap());
    let size = u64::from_le_bytes(bytes[48..56].try_into().unwrap());
    let flags = u32::from_le_bytes(bytes[56..60].try_into().unwrap());
    let namespace = bytes[65];
    let mut name = Vec::new();
    name.try_reserve_exact(name_len)
        .map_err(|_| FsError::BufferTooSmall)?;
    for index in 0..name_len {
        let at = 66 + index * 2;
        name.push(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
    }
    Ok(FileName {
        parent,
        size,
        flags,
        namespace,
        name,
    })
}

pub fn data(record: &FileRecord) -> Option<&Attribute> {
    record
        .attrs
        .iter()
        .find(|attr| attr.kind == ATTR_DATA && attr.name.is_empty())
}

pub fn index_root(record: &FileRecord) -> Option<&Attribute> {
    record
        .attrs
        .iter()
        .find(|attr| attr.kind == ATTR_INDEX_ROOT)
}

pub fn index_allocation(record: &FileRecord) -> Option<&Attribute> {
    record
        .attrs
        .iter()
        .find(|attr| attr.kind == ATTR_INDEX_ALLOCATION)
}
