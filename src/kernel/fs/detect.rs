use crate::kernel::drivers::block::BlockDevice;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FsKind {
    Fat,
    Ntfs,
    ExFat,
    BitLocker,
    Unknown,
}

impl FsKind {
    pub fn label(self) -> &'static str {
        match self {
            FsKind::Fat => "FAT",
            FsKind::Ntfs => "NTFS",
            FsKind::ExFat => "exFAT",
            FsKind::BitLocker => "BitLocker",
            FsKind::Unknown => "unknown",
        }
    }

    pub fn is_readable(self) -> bool {
        matches!(self, FsKind::Fat | FsKind::Ntfs | FsKind::ExFat)
    }
}

pub fn probe(drive: &dyn BlockDevice, start_lba: u32) -> FsKind {
    let mut sector = [0u8; 512];
    if drive.read_sector(start_lba, &mut sector).is_err() {
        return FsKind::Unknown;
    }
    probe_sector(&sector)
}

pub fn probe_sector(sector: &[u8; 512]) -> FsKind {
    if sector[510] != 0x55 || sector[511] != 0xAA {
        return FsKind::Unknown;
    }
    if &sector[3..11] == b"-FVE-FS-" {
        return FsKind::BitLocker;
    }
    if &sector[3..11] == b"NTFS    " {
        return FsKind::Ntfs;
    }
    if &sector[3..11] == b"EXFAT   " {
        return FsKind::ExFat;
    }
    if is_fat_bpb(sector) {
        return FsKind::Fat;
    }
    FsKind::Unknown
}

fn is_fat_bpb(sector: &[u8; 512]) -> bool {
    if sector[0] != 0xEB && sector[0] != 0xE9 {
        return false;
    }
    let bytes_per_sector = u16::from_le_bytes([sector[11], sector[12]]);
    if !matches!(bytes_per_sector, 512 | 1024 | 2048 | 4096) {
        return false;
    }
    let sectors_per_cluster = sector[13];
    if sectors_per_cluster == 0 || !sectors_per_cluster.is_power_of_two() {
        return false;
    }
    let reserved = u16::from_le_bytes([sector[14], sector[15]]);
    reserved != 0 && matches!(sector[16], 1 | 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sector() -> [u8; 512] {
        let mut sector = [0u8; 512];
        sector[510] = 0x55;
        sector[511] = 0xAA;
        sector
    }

    #[test]
    fn detects_ntfs() {
        let mut sector = sector();
        sector[3..11].copy_from_slice(b"NTFS    ");
        assert_eq!(probe_sector(&sector), FsKind::Ntfs);
    }

    #[test]
    fn detects_bitlocker() {
        let mut sector = sector();
        sector[3..11].copy_from_slice(b"-FVE-FS-");
        assert_eq!(probe_sector(&sector), FsKind::BitLocker);
        assert!(!FsKind::BitLocker.is_readable());
    }

    #[test]
    fn detects_exfat() {
        let mut sector = sector();
        sector[3..11].copy_from_slice(b"EXFAT   ");
        assert_eq!(probe_sector(&sector), FsKind::ExFat);
    }

    #[test]
    fn detects_fat() {
        let mut sector = sector();
        sector[0] = 0xEB;
        sector[11..13].copy_from_slice(&512u16.to_le_bytes());
        sector[13] = 8;
        sector[14..16].copy_from_slice(&32u16.to_le_bytes());
        sector[16] = 2;
        assert_eq!(probe_sector(&sector), FsKind::Fat);
    }

    #[test]
    fn rejects_empty_signature() {
        assert_eq!(probe_sector(&[0u8; 512]), FsKind::Unknown);
    }
}
