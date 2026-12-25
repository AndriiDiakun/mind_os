use crate::kernel::fs::FsError;

const OEM_OFFSET: usize = 3;
const VOLUME_LENGTH: usize = 72;
const FAT_OFFSET: usize = 80;
const FAT_LENGTH: usize = 84;
const CLUSTER_HEAP_OFFSET: usize = 88;
const CLUSTER_COUNT: usize = 92;
const ROOT_CLUSTER: usize = 96;
const VOLUME_FLAGS: usize = 106;
const BYTES_PER_SECTOR_SHIFT: usize = 108;
const SECTORS_PER_CLUSTER_SHIFT: usize = 109;
const NUMBER_OF_FATS: usize = 110;

#[derive(Clone, Copy, Debug)]
pub struct Boot {
    pub sectors_per_cluster: u32,
    pub cluster_size: u32,
    pub fat_offset: u32,
    pub fat_length: u32,
    pub cluster_heap_offset: u32,
    pub cluster_count: u32,
    pub root_cluster: u32,
    pub volume_flags: u16,
    pub number_of_fats: u8,
}

pub fn parse(sector: &[u8; 512]) -> Result<Boot, FsError> {
    if &sector[OEM_OFFSET..OEM_OFFSET + 8] != b"EXFAT   " {
        return Err(FsError::NotFat);
    }
    if sector[510] != 0x55 || sector[511] != 0xAA {
        return Err(FsError::BadSignature);
    }
    let sector_shift = sector[BYTES_PER_SECTOR_SHIFT] as u32;
    if !(9..=12).contains(&sector_shift) {
        return Err(FsError::SectorSize);
    }
    if sector_shift != 9 {
        return Err(FsError::SectorSize);
    }
    let cluster_shift = sector[SECTORS_PER_CLUSTER_SHIFT] as u32;
    if sector_shift + cluster_shift > 25 {
        return Err(FsError::Corrupt);
    }
    let sectors_per_cluster = 1u32 << cluster_shift;
    let cluster_size = sectors_per_cluster * 512;

    let fat_offset = u32::from_le_bytes(
        sector[FAT_OFFSET..FAT_OFFSET + 4].try_into().unwrap(),
    );
    let fat_length = u32::from_le_bytes(
        sector[FAT_LENGTH..FAT_LENGTH + 4].try_into().unwrap(),
    );
    let cluster_heap_offset = u32::from_le_bytes(
        sector[CLUSTER_HEAP_OFFSET..CLUSTER_HEAP_OFFSET + 4]
            .try_into()
            .unwrap(),
    );
    let cluster_count = u32::from_le_bytes(
        sector[CLUSTER_COUNT..CLUSTER_COUNT + 4].try_into().unwrap(),
    );
    let root_cluster = u32::from_le_bytes(
        sector[ROOT_CLUSTER..ROOT_CLUSTER + 4].try_into().unwrap(),
    );
    let volume_flags = u16::from_le_bytes([sector[VOLUME_FLAGS], sector[VOLUME_FLAGS + 1]]);
    let number_of_fats = sector[NUMBER_OF_FATS];
    let volume_length = u64::from_le_bytes(
        sector[VOLUME_LENGTH..VOLUME_LENGTH + 8].try_into().unwrap(),
    );

    if fat_length == 0 || cluster_count == 0 || !matches!(number_of_fats, 1 | 2) {
        return Err(FsError::Corrupt);
    }
    let last_cluster = cluster_count.checked_add(1).ok_or(FsError::Corrupt)?;
    if root_cluster < 2 || root_cluster > last_cluster {
        return Err(FsError::Corrupt);
    }
    let fat_end = fat_offset as u64 + fat_length as u64 * number_of_fats as u64;
    if fat_end > cluster_heap_offset as u64 {
        return Err(FsError::Corrupt);
    }
    let required_fat = ((cluster_count as u64 + 2) * 4).div_ceil(512);
    if fat_length as u64 * (number_of_fats as u64) < required_fat {
        return Err(FsError::Corrupt);
    }
    let heap_end = cluster_heap_offset as u64 + cluster_count as u64 * sectors_per_cluster as u64;
    if heap_end > volume_length {
        return Err(FsError::Corrupt);
    }

    Ok(Boot {
        sectors_per_cluster,
        cluster_size,
        fat_offset,
        fat_length,
        cluster_heap_offset,
        cluster_count,
        root_cluster,
        volume_flags,
        number_of_fats,
    })
}
