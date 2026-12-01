use alloc::vec::Vec;
use crate::kernel::fs::FsError;
use super::record::{
    Attribute, FileRecord, ATTR_DATA, ATTR_INDEX_ALLOCATION, ATTR_INDEX_ROOT,
};

#[derive(Clone, Debug)]
pub struct FileName {
    pub parent: u64,
    pub size: u64,
    pub flags: u32,
    pub namespace: u8,
    pub name: Vec<u16>,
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
    let mut name = Vec::with_capacity(name_len);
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
