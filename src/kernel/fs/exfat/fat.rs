use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::FsError;
use super::Layout;

pub const FAT_EOC: u32 = 0xFFFF_FFFF;
const FAT_TERMINAL: u32 = 0xFFFF_FFF7;

pub fn read(drive: &dyn BlockDevice, layout: &Layout, cluster: u32) -> Result<u32, FsError> {
    let offset = cluster as u64 * 4;
    if offset + 4 > layout.fat_sectors as u64 * 512 {
        return Err(FsError::Corrupt);
    }
    let sector = layout.fat_lba + (offset / 512) as u32;
    let within = (offset % 512) as usize;
    let mut buf = [0u8; 512];
    drive.read_sector(sector, &mut buf)?;
    Ok(u32::from_le_bytes([
        buf[within],
        buf[within + 1],
        buf[within + 2],
        buf[within + 3],
    ]))
}

pub fn write(
    drive: &dyn BlockDevice,
    layout: &Layout,
    cluster: u32,
    value: u32,
) -> Result<(), FsError> {
    let offset = cluster as u64 * 4;
    if offset + 4 > layout.fat_sectors as u64 * 512 {
        return Err(FsError::Corrupt);
    }
    let sector = layout.fat_lba + (offset / 512) as u32;
    let within = (offset % 512) as usize;
    let mut buf = [0u8; 512];
    drive.read_sector(sector, &mut buf)?;
    buf[within..within + 4].copy_from_slice(&value.to_le_bytes());
    drive.write_sector(sector, &buf)
}

pub fn next(drive: &dyn BlockDevice, layout: &Layout, cluster: u32) -> Result<Option<u32>, FsError> {
    let value = read(drive, layout, cluster)?;
    if value < 2 || value >= FAT_TERMINAL || !layout.valid_cluster(value) {
        Ok(None)
    } else {
        Ok(Some(value))
    }
}

pub fn collect_chain(
    drive: &dyn BlockDevice,
    layout: &Layout,
    first: u32,
    limit: u64,
) -> Result<Vec<u32>, FsError> {
    if limit == 0 || !layout.valid_cluster(first) {
        return Ok(Vec::new());
    }
    let bound = limit.min(layout.cluster_count as u64);
    let mut chain = Vec::new();
    let mut current = first;
    let mut power = 1u64;
    let mut lam = 0u64;
    let mut tortoise = first;
    while (chain.len() as u64) < bound {
        chain.push(current);
        match next(drive, layout, current)? {
            Some(value) => {
                current = value;
                lam += 1;
                if current == tortoise {
                    return Err(FsError::Corrupt);
                }
                if lam == power {
                    tortoise = current;
                    power = power.saturating_mul(2);
                    lam = 0;
                }
            }
            None => break,
        }
    }
    Ok(chain)
}
