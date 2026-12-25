#![allow(dead_code)]

extern crate alloc;

mod kernel {
    pub mod drivers {
        pub mod block {
            use crate::kernel::fs::FsError;

            pub const SECTOR_SIZE: usize = 512;

            pub trait BlockDevice {
                fn id(&self) -> u8;
                fn model(&self) -> &str;
                fn sectors(&self) -> u32;
                fn read_sector(&self, lba: u32, buf: &mut [u8]) -> Result<(), FsError>;
                fn write_sector(&self, lba: u32, buf: &[u8]) -> Result<(), FsError>;
            }
        }
    }

    pub mod fs {
        pub use crate::detect;

        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum FsError {
            NotFat,
            ReadError,
            Corrupt,
        }
    }

    pub mod utils {
        pub mod bootlog {
            pub fn log(_text: &str) {}
        }
    }
}

#[path = "../src/kernel/fs/detect.rs"]
pub mod detect;

#[path = "../src/kernel/fs/partition.rs"]
mod partition;

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;
    use crate::detect::FsKind;
    use crate::kernel::drivers::block::BlockDevice;
    use crate::kernel::fs::FsError;
    use crate::partition::{
        choose_default, gpt_entries, scan_partitions, PartitionInfo, PartitionKind,
    };

    const SECTOR: usize = 512;
    const TOTAL: u32 = 4096;
    const ESP_GUID: [u8; 16] = [
        0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9,
        0x3B,
    ];
    const BASIC_GUID: [u8; 16] = [
        0xA2, 0x0A, 0xD0, 0xEB, 0xE5, 0xB9, 0x33, 0x44, 0x87, 0xC0, 0x68, 0xB6, 0xB7, 0x26, 0x99,
        0xC7,
    ];
    const RECOVERY_GUID: [u8; 16] = [
        0xA4, 0xBB, 0x94, 0xDE, 0xD1, 0x06, 0x40, 0x4D, 0xA1, 0x6A, 0xBF, 0xD5, 0x01, 0x79, 0xD6,
        0xAC,
    ];
    const MSR_GUID: [u8; 16] = [
        0x16, 0xE3, 0xC9, 0xE3, 0x5C, 0x0B, 0xB8, 0x4D, 0x81, 0x7D, 0xF9, 0x2D, 0xF0, 0x02, 0x15,
        0xAE,
    ];

    struct MemDisk {
        data: Vec<u8>,
    }

    impl MemDisk {
        fn new(sectors: u32) -> Self {
            Self {
                data: vec![0u8; sectors as usize * SECTOR],
            }
        }

        fn write_at(&mut self, offset: usize, bytes: &[u8]) {
            self.data[offset..offset + bytes.len()].copy_from_slice(bytes);
        }

        fn put_sector(&mut self, lba: u32, bytes: &[u8; SECTOR]) {
            self.write_at(lba as usize * SECTOR, bytes);
        }
    }

    impl BlockDevice for MemDisk {
        fn id(&self) -> u8 {
            0
        }

        fn model(&self) -> &str {
            "mem"
        }

        fn sectors(&self) -> u32 {
            (self.data.len() / SECTOR) as u32
        }

        fn read_sector(&self, lba: u32, buf: &mut [u8]) -> Result<(), FsError> {
            if buf.len() < SECTOR || lba >= self.sectors() {
                return Err(FsError::ReadError);
            }
            let start = lba as usize * SECTOR;
            buf[..SECTOR].copy_from_slice(&self.data[start..start + SECTOR]);
            Ok(())
        }

        fn write_sector(&self, _lba: u32, _buf: &[u8]) -> Result<(), FsError> {
            Ok(())
        }
    }

    fn put_u32(buf: &mut [u8], offset: usize, value: u32) {
        buf[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(buf: &mut [u8], offset: usize, value: u64) {
        buf[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn boot_sector(kind: FsKind) -> [u8; SECTOR] {
        let mut sector = [0u8; SECTOR];
        match kind {
            FsKind::Fat => {
                sector[0] = 0xEB;
                sector[11..13].copy_from_slice(&512u16.to_le_bytes());
                sector[13] = 8;
                sector[14..16].copy_from_slice(&32u16.to_le_bytes());
                sector[16] = 2;
            }
            FsKind::Ntfs => sector[3..11].copy_from_slice(b"NTFS    "),
            FsKind::ExFat => sector[3..11].copy_from_slice(b"EXFAT   "),
            FsKind::BitLocker => sector[3..11].copy_from_slice(b"-FVE-FS-"),
            FsKind::Unknown => return sector,
        }
        sector[510] = 0x55;
        sector[511] = 0xAA;
        sector
    }

    struct GptSpec {
        start: u32,
        sectors: u32,
        guid: [u8; 16],
        boot: [u8; SECTOR],
    }

    fn build_gpt(specs: &[GptSpec]) -> MemDisk {
        let mut disk = MemDisk::new(TOTAL);
        let mut mbr = [0u8; SECTOR];
        mbr[446 + 4] = 0xEE;
        put_u32(&mut mbr, 446 + 8, 1);
        put_u32(&mut mbr, 446 + 12, TOTAL - 1);
        mbr[510] = 0x55;
        mbr[511] = 0xAA;
        disk.put_sector(0, &mbr);

        let mut header = [0u8; SECTOR];
        header[0..8].copy_from_slice(b"EFI PART");
        put_u32(&mut header, 72, 2);
        put_u32(&mut header, 80, 128);
        put_u32(&mut header, 84, 128);
        disk.put_sector(1, &header);

        for (index, spec) in specs.iter().enumerate() {
            let mut entry = [0u8; 128];
            entry[0..16].copy_from_slice(&spec.guid);
            entry[16..32].copy_from_slice(&spec.guid);
            put_u64(&mut entry, 32, spec.start as u64);
            put_u64(&mut entry, 40, (spec.start + spec.sectors - 1) as u64);
            disk.write_at(2 * SECTOR + index * 128, &entry);
            disk.put_sector(spec.start, &spec.boot);
        }
        disk
    }

    fn windows_disk(encrypted: bool) -> MemDisk {
        let data_fs = if encrypted {
            FsKind::BitLocker
        } else {
            FsKind::Ntfs
        };
        build_gpt(&[
            GptSpec {
                start: 64,
                sectors: 64,
                guid: RECOVERY_GUID,
                boot: boot_sector(FsKind::Ntfs),
            },
            GptSpec {
                start: 128,
                sectors: 64,
                guid: ESP_GUID,
                boot: boot_sector(FsKind::Fat),
            },
            GptSpec {
                start: 192,
                sectors: 16,
                guid: MSR_GUID,
                boot: boot_sector(FsKind::Unknown),
            },
            GptSpec {
                start: 256,
                sectors: 2048,
                guid: BASIC_GUID,
                boot: boot_sector(data_fs),
            },
        ])
    }

    fn build_mbr(entries: &[(u8, u32, u32, FsKind)]) -> MemDisk {
        let mut disk = MemDisk::new(TOTAL);
        let mut mbr = [0u8; SECTOR];
        for (slot, (kind, start, sectors, fs)) in entries.iter().enumerate() {
            let offset = 446 + slot * 16;
            mbr[offset + 4] = *kind;
            put_u32(&mut mbr, offset + 8, *start);
            put_u32(&mut mbr, offset + 12, *sectors);
            disk.put_sector(*start, &boot_sector(*fs));
        }
        mbr[510] = 0x55;
        mbr[511] = 0xAA;
        disk.put_sector(0, &mbr);
        disk
    }

    fn find(parts: &[PartitionInfo], number: u32) -> PartitionInfo {
        *parts
            .iter()
            .find(|part| part.number == number)
            .unwrap_or_else(|| panic!("partition {number} missing"))
    }

    #[test]
    fn scans_gpt_partitions_honestly() {
        let disk = windows_disk(true);
        let parts = scan_partitions(&disk);
        assert_eq!(parts.len(), 4);

        let recovery = find(&parts, 1);
        assert_eq!(recovery.kind, PartitionKind::Recovery);
        assert_eq!(recovery.fs, FsKind::Ntfs);

        let esp = find(&parts, 2);
        assert_eq!(esp.kind, PartitionKind::Esp);
        assert_eq!(esp.fs, FsKind::Fat);

        let msr = find(&parts, 3);
        assert_eq!(msr.kind, PartitionKind::Msr);
        assert_eq!(msr.fs, FsKind::Unknown);
        assert!(msr.is_system());

        let data = find(&parts, 4);
        assert_eq!(data.kind, PartitionKind::BasicData);
        assert_eq!(data.fs, FsKind::BitLocker);
        assert!(!data.is_readable());
        assert_eq!(data.size_mb(), 1);
    }

    #[test]
    fn default_picks_readable_data_only() {
        let parts = scan_partitions(&windows_disk(false));
        let chosen = choose_default(&parts).expect("data partition");
        assert_eq!(chosen.number, 4);
        assert_eq!(chosen.fs, FsKind::Ntfs);
    }

    #[test]
    fn default_skips_encrypted_and_system_partitions() {
        let parts = scan_partitions(&windows_disk(true));
        assert!(choose_default(&parts).is_none());
    }

    #[test]
    fn default_prefers_ntfs_over_fat_data() {
        let disk = build_gpt(&[
            GptSpec {
                start: 64,
                sectors: 64,
                guid: BASIC_GUID,
                boot: boot_sector(FsKind::Fat),
            },
            GptSpec {
                start: 128,
                sectors: 64,
                guid: BASIC_GUID,
                boot: boot_sector(FsKind::Ntfs),
            },
        ]);
        let parts = scan_partitions(&disk);
        assert_eq!(choose_default(&parts).map(|part| part.number), Some(2));
    }

    #[test]
    fn rejects_out_of_device_gpt_and_mbr_entries() {
        let mut disk = build_gpt(&[]);
        disk.write_at(SECTOR + 72, &0xFFFF_FFF0u32.to_le_bytes());
        assert!(gpt_entries(&disk).is_err());

        let disk = build_gpt(&[GptSpec {
            start: 4000,
            sectors: 1000,
            guid: BASIC_GUID,
            boot: boot_sector(FsKind::Fat),
        }]);
        assert!(scan_partitions(&disk).is_empty());

        let mut disk = MemDisk::new(TOTAL);
        let mut mbr = [0u8; SECTOR];
        mbr[446 + 4] = 0x0C;
        put_u32(&mut mbr, 446 + 8, 4000);
        put_u32(&mut mbr, 446 + 12, 1000);
        mbr[510] = 0x55;
        mbr[511] = 0xAA;
        disk.put_sector(0, &mbr);
        assert!(scan_partitions(&disk).is_empty());
    }

    #[test]
    fn maps_mbr_types_and_superfloppy() {
        let disk = build_mbr(&[
            (0x27, 64, 64, FsKind::Ntfs),
            (0x0C, 128, 64, FsKind::Fat),
        ]);
        let parts = scan_partitions(&disk);
        assert_eq!(parts.len(), 2);
        assert_eq!(find(&parts, 1).kind, PartitionKind::Recovery);
        assert_eq!(find(&parts, 2).kind, PartitionKind::Fat);
        assert_eq!(choose_default(&parts).map(|part| part.number), Some(2));

        let mut superfloppy = MemDisk::new(TOTAL);
        superfloppy.put_sector(0, &boot_sector(FsKind::Fat));
        let parts = scan_partitions(&superfloppy);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].number, 0);
        assert_eq!(parts[0].kind, PartitionKind::Fat);
        assert_eq!(choose_default(&parts).map(|part| part.number), Some(0));
    }
}
