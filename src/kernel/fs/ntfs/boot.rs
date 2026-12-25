use crate::kernel::fs::FsError;

const OEM_OFFSET: usize = 3;
const OEM_LEN: usize = 8;
const BYTES_PER_SECTOR: usize = 11;
const SECTORS_PER_CLUSTER: usize = 13;
const MFT_LCN: usize = 48;
const MFT_RECORD_SIZE: usize = 64;
const INDEX_RECORD_SIZE: usize = 68;

#[derive(Clone, Copy, Debug)]
pub struct Boot {
    pub bytes_per_sector: u32,
    pub cluster_size: u32,
    pub mft_lcn: u64,
    pub mft_record_size: u32,
    pub index_record_size: u32,
}

pub fn parse(sector: &[u8; 512]) -> Result<Boot, FsError> {
    if &sector[OEM_OFFSET..OEM_OFFSET + OEM_LEN] != b"NTFS    " {
        return Err(FsError::NotFat);
    }
    if sector[510] != 0x55 || sector[511] != 0xAA {
        return Err(FsError::BadSignature);
    }
    let bytes_per_sector =
        u16::from_le_bytes([sector[BYTES_PER_SECTOR], sector[BYTES_PER_SECTOR + 1]]) as u32;
    if !bytes_per_sector.is_power_of_two() || !(256..=4096).contains(&bytes_per_sector) {
        return Err(FsError::SectorSize);
    }
    let sectors_per_cluster = sector[SECTORS_PER_CLUSTER] as u32;
    if sectors_per_cluster == 0 || !sectors_per_cluster.is_power_of_two() {
        return Err(FsError::Corrupt);
    }
    let cluster_size = bytes_per_sector
        .checked_mul(sectors_per_cluster)
        .ok_or(FsError::Corrupt)?;
    let mft_lcn = u64::from_le_bytes(sector[MFT_LCN..MFT_LCN + 8].try_into().unwrap());
    let mft_record_size = record_size(sector[MFT_RECORD_SIZE], cluster_size)?;
    let index_record_size = record_size(sector[INDEX_RECORD_SIZE], cluster_size)?;
    Ok(Boot {
        bytes_per_sector,
        cluster_size,
        mft_lcn,
        mft_record_size,
        index_record_size,
    })
}

fn record_size(raw: u8, cluster_size: u32) -> Result<u32, FsError> {
    let value = raw as i8;
    let size = if value > 0 {
        cluster_size
            .checked_mul(value as u32)
            .ok_or(FsError::Corrupt)?
    } else if value < 0 {
        1u32
            .checked_shl(value.unsigned_abs() as u32)
            .ok_or(FsError::Corrupt)?
    } else {
        return Err(FsError::Corrupt);
    };
    if size < 512 || !size.is_power_of_two() || size > 65536 {
        return Err(FsError::Corrupt);
    }
    Ok(size)
}
