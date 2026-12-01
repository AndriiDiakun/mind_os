use alloc::string::String;
use super::dma::PAGE_BYTES;
use super::regs::parse_ascii_field;
use crate::kernel::drivers::block::SECTOR_SIZE;

const MODEL_OFFSET: usize = 24;
const MODEL_BYTES: usize = 40;
const MDTS_OFFSET: usize = 77;
const MDTS_MAX_SHIFT: u8 = 20;

pub struct ControllerInfo {
    pub model: String,
    pub max_sectors: Option<u32>,
}

pub fn controller(data: &[u8]) -> ControllerInfo {
    let mdts = data.get(MDTS_OFFSET).copied().unwrap_or(0);
    ControllerInfo {
        model: parse_ascii_field(data, MODEL_OFFSET, MODEL_BYTES),
        max_sectors: transfer_limit(mdts),
    }
}

pub fn namespace_sectors(data: &[u8]) -> u64 {
    let mut raw = [0u8; 8];
    let available = data.len().min(raw.len());
    raw[..available].copy_from_slice(&data[..available]);
    u64::from_le_bytes(raw)
}

fn transfer_limit(mdts: u8) -> Option<u32> {
    if mdts == 0 {
        return None;
    }
    let pages = 1u32 << mdts.min(MDTS_MAX_SHIFT);
    Some(pages * (PAGE_BYTES / SECTOR_SIZE) as u32)
}
