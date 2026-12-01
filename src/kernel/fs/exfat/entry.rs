use alloc::vec::Vec;
use crate::kernel::fs::FsError;
use crate::kernel::utils::cmos;

pub const ENTRY_END: u8 = 0x00;
pub const ENTRY_BITMAP: u8 = 0x81;
pub const ENTRY_UPCASE: u8 = 0x82;
pub const ENTRY_VOLUME_LABEL: u8 = 0x83;
pub const ENTRY_FILE: u8 = 0x85;
pub const ENTRY_STREAM: u8 = 0xC0;
pub const ENTRY_NAME: u8 = 0xC1;

pub const ATTR_DIRECTORY: u16 = 0x10;
pub const ATTR_ARCHIVE: u16 = 0x20;

pub const FLAG_ALLOCATION: u8 = 0x01;
pub const FLAG_NO_FAT_CHAIN: u8 = 0x02;

const FALLBACK_TIMESTAMP: u32 = (40 << 25) | (1 << 21) | (1 << 16);

pub fn is_free(entry: &[u8; 32]) -> bool {
    entry[0] & 0x80 == 0
}

pub fn checksum(entries: &[[u8; 32]]) -> u16 {
    let mut sum = 0u16;
    for (index, entry) in entries.iter().enumerate() {
        for (offset, byte) in entry.iter().enumerate() {
            if index == 0 && (offset == 2 || offset == 3) {
                continue;
            }
            sum = (sum >> 1) | ((sum & 1) << 15);
            sum = sum.wrapping_add(*byte as u16);
        }
    }
    sum
}

pub fn timestamp() -> u32 {
    match cmos::now() {
        Some(now) => encode(
            now.year,
            now.month,
            now.day,
            now.hour,
            now.minute,
            now.second,
        ),
        None => FALLBACK_TIMESTAMP,
    }
}

fn encode(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> u32 {
    let year = (year.clamp(1980, 2107) - 1980) as u32;
    (year << 25)
        | ((month as u32 & 0x0F) << 21)
        | ((day as u32 & 0x1F) << 16)
        | ((hour as u32 & 0x1F) << 11)
        | ((minute as u32 & 0x3F) << 5)
        | (second as u32 / 2 & 0x1F)
}

pub fn encode_name(name: &str) -> Result<Vec<u16>, FsError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err(FsError::InvalidName);
    }
    if trimmed.ends_with('.') || trimmed.ends_with(' ') {
        return Err(FsError::InvalidName);
    }
    let mut units = Vec::new();
    for ch in trimmed.chars() {
        if (ch as u32) < 0x20 || "\"*/:<>?\\|".contains(ch) {
            return Err(FsError::InvalidName);
        }
        let mut buf = [0u16; 2];
        for unit in ch.encode_utf16(&mut buf) {
            units.push(*unit);
        }
    }
    if units.is_empty() || units.len() > 255 {
        return Err(FsError::InvalidName);
    }
    Ok(units)
}
