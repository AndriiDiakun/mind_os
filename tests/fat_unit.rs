#![allow(dead_code)]

extern crate alloc;

mod kernel {
    pub mod drivers {
        pub mod block {
            use crate::kernel::fs::FsError;

            pub trait BlockDevice {
                fn id(&self) -> u8;
                fn model(&self) -> &str;
                fn sectors(&self) -> u32;
                fn read_sector(&self, lba: u32, buf: &mut [u8]) -> Result<(), FsError>;
                fn write_sector(&self, lba: u32, buf: &[u8]) -> Result<(), FsError>;
                fn read_sectors(
                    &self,
                    start_lba: u32,
                    count: u32,
                    buf: &mut [u8],
                ) -> Result<(), FsError>;
                fn write_sectors(
                    &self,
                    start_lba: u32,
                    count: u32,
                    buf: &[u8],
                ) -> Result<(), FsError>;
                fn sync(&self) {}
            }
        }
    }

    pub mod fs {
        use alloc::vec::Vec;

        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum FsError {
            NoDrive,
            NoMount,
            NoBootVolume,
            DriveNotFound,
            DriveOffline,
            NotFound,
            DirNotFound,
            BadSignature,
            NotFat,
            SectorSize,
            ReadError,
            WriteError,
            ReadOnly,
            ReadOnlyFs,
            UnsupportedFs,
            Encrypted,
            PartitionNotFound,
            UnsupportedFeature,
            Corrupt,
            InvalidName,
            IsDir,
            NotDir,
            DirNotEmpty,
            Busy,
            Timeout,
            BufferTooSmall,
            NoSpace,
            Exists,
        }

        #[derive(Clone, Copy)]
        pub struct BootVolume {
            pub start_lba: u32,
            pub sectors: u32,
            pub signature: [u8; 16],
            pub is_gpt: bool,
        }

        pub mod detect {
            #[derive(Clone, Copy, PartialEq, Eq, Debug)]
            pub enum FsKind {
                Fat,
                Ntfs,
                ExFat,
                BitLocker,
                Unknown,
            }

            impl FsKind {
                pub fn is_readable(self) -> bool {
                    matches!(self, Self::Fat | Self::Ntfs | Self::ExFat)
                }
            }
        }

        pub mod entry {
            include!("../src/kernel/fs/entry.rs");
        }

        pub mod name {
            include!("../src/kernel/fs/name.rs");
        }

        pub mod volume {
            include!("../src/kernel/fs/volume.rs");
        }

        pub use name::{eq_ignore_case, name_matches};
        pub use crate::fat;

        pub mod partition {
            use alloc::vec::Vec;
            use super::super::drivers::block::BlockDevice;
            use super::FsError;

            pub const GPT_CANDIDATE_LIMIT: usize = 8;

            pub struct GptEntry {
                pub start: u32,
                pub sectors: u32,
            }

            pub fn gpt_entries(_drive: &dyn BlockDevice) -> Result<Vec<GptEntry>, FsError> {
                Ok(Vec::new())
            }

            pub fn gpt_has_partition(
                _drive: &dyn BlockDevice,
                _signature: Option<&[u8; 16]>,
                _start_lba: u32,
            ) -> bool {
                false
            }

            pub fn mbr_has_partition(
                _drive: &dyn BlockDevice,
                _signature: Option<&[u8; 16]>,
                _start_lba: u32,
            ) -> bool {
                false
            }

            pub fn superfloppy_fat(_drive: &dyn BlockDevice) -> bool {
                false
            }
        }
    }

    pub mod utils {
        pub mod bootlog {
            pub fn log(_text: &str) {}
        }

        pub mod cmos {
            pub struct DateTime {
                pub year: u16,
                pub month: u8,
                pub day: u8,
                pub hour: u8,
                pub minute: u8,
                pub second: u8,
            }

            pub fn now() -> Option<DateTime> {
                None
            }

            pub fn seconds_of_day() -> u32 {
                0
            }
        }
    }
}

#[path = "../src/kernel/fs/fat.rs"]
pub mod fat;

#[path = "../src/kernel/fs/fat_path.rs"]
mod fat_path;

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;
    use crate::kernel::drivers::block::BlockDevice;
    use crate::kernel::fs::entry::{file_node, FsEntry};
    use crate::kernel::fs::volume::{FileReader, FileSystem};
    use crate::kernel::fs::FsError;
    use crate::fat::FatFs;

    const SECTOR: usize = 512;
    const TOTAL_SECTORS: u32 = 256;
    const FAT_LBA: u32 = 1;
    const ROOT_LBA: u32 = 2;

    struct MemDisk {
        data: Vec<u8>,
    }

    impl MemDisk {
        fn new() -> Self {
            Self {
                data: vec![0u8; TOTAL_SECTORS as usize * SECTOR],
            }
        }

        fn sector(&self, lba: u32) -> [u8; SECTOR] {
            let start = lba as usize * SECTOR;
            let mut out = [0u8; SECTOR];
            out.copy_from_slice(&self.data[start..start + SECTOR]);
            out
        }

        fn put_sector(&mut self, lba: u32, bytes: &[u8; SECTOR]) {
            let start = lba as usize * SECTOR;
            self.data[start..start + SECTOR].copy_from_slice(bytes);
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
            TOTAL_SECTORS
        }

        fn read_sector(&self, lba: u32, buf: &mut [u8]) -> Result<(), FsError> {
            let start = lba as usize * SECTOR;
            if lba >= TOTAL_SECTORS || start + SECTOR > self.data.len() {
                return Err(FsError::ReadError);
            }
            buf[..SECTOR].copy_from_slice(&self.data[start..start + SECTOR]);
            Ok(())
        }

        fn write_sector(&self, _lba: u32, _buf: &[u8]) -> Result<(), FsError> {
            Err(FsError::ReadOnly)
        }

        fn read_sectors(
            &self,
            start_lba: u32,
            count: u32,
            buf: &mut [u8],
        ) -> Result<(), FsError> {
            if buf.len() < count as usize * SECTOR {
                return Err(FsError::BufferTooSmall);
            }
            for index in 0..count {
                let offset = index as usize * SECTOR;
                self.read_sector(start_lba + index, &mut buf[offset..offset + SECTOR])?;
            }
            Ok(())
        }

        fn write_sectors(&self, _start_lba: u32, _count: u32, _buf: &[u8]) -> Result<(), FsError> {
            Err(FsError::ReadOnly)
        }
    }

    fn boot_sector() -> [u8; SECTOR] {
        let mut boot = [0u8; SECTOR];
        boot[0] = 0xEB;
        boot[1] = 0x3C;
        boot[2] = 0x90;
        boot[11..13].copy_from_slice(&512u16.to_le_bytes());
        boot[13] = 1;
        boot[14..16].copy_from_slice(&1u16.to_le_bytes());
        boot[16] = 1;
        boot[17..19].copy_from_slice(&16u16.to_le_bytes());
        boot[19..21].copy_from_slice(&(TOTAL_SECTORS as u16).to_le_bytes());
        boot[22..24].copy_from_slice(&1u16.to_le_bytes());
        boot[510] = 0x55;
        boot[511] = 0xAA;
        boot
    }

    fn short_entry(name: &[u8; 11], attr: u8, cluster: u32, size: u32) -> [u8; 32] {
        let mut entry = [0u8; 32];
        entry[0..11].copy_from_slice(name);
        entry[11] = attr;
        entry[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
        entry[26..28].copy_from_slice(&((cluster & 0xFFFF) as u16).to_le_bytes());
        entry[28..32].copy_from_slice(&size.to_le_bytes());
        entry
    }

    fn put_root_entry(root: &mut [u8; SECTOR], index: usize, entry: &[u8; 32]) {
        let at = index * 32;
        root[at..at + 32].copy_from_slice(entry);
    }

    fn image() -> MemDisk {
        let mut disk = MemDisk::new();
        disk.put_sector(0, &boot_sector());
        let mut fat = [0u8; SECTOR];
        fat[0..2].copy_from_slice(&0xFFF8u16.to_le_bytes());
        fat[2..4].copy_from_slice(&0xFFFFu16.to_le_bytes());
        disk.put_sector(FAT_LBA, &fat);
        disk
    }

    fn set_fat16(disk: &mut MemDisk, cluster: u32, value: u16) {
        let mut fat = disk.sector(FAT_LBA);
        let at = cluster as usize * 2;
        fat[at..at + 2].copy_from_slice(&value.to_le_bytes());
        disk.put_sector(FAT_LBA, &fat);
    }

    #[test]
    fn rejects_cyclic_directory_chain() {
        let mut disk = image();
        let mut root = [0u8; SECTOR];
        put_root_entry(&mut root, 0, &short_entry(b"LOOP       ", 0x10, 2, 0));
        disk.put_sector(ROOT_LBA, &root);
        let mut directory = [0u8; SECTOR];
        for index in 0..16 {
            let mut name = *b"FILE0000TXT";
            name[4] = b'A' + index as u8;
            directory[index * 32..index * 32 + 32]
                .copy_from_slice(&short_entry(&name, 0x20, 0, 0));
        }
        let data_lba = ROOT_LBA + 1;
        disk.put_sector(data_lba, &directory);
        set_fat16(&mut disk, 2, 2);

        let fs = FatFs::open_at(&disk, 0, TOTAL_SECTORS).unwrap();
        let entries = fs.list_directory(&disk, 0).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].is_dir);
        assert_eq!(
            fs.list_directory(&disk, entries[0].first_cluster).unwrap_err(),
            FsError::Corrupt
        );
    }

    #[test]
    fn rejects_invalid_cluster_from_directory_or_node() {
        let mut disk = image();
        let mut root = [0u8; SECTOR];
        put_root_entry(
            &mut root,
            0,
            &short_entry(b"BAD     BIN", 0x20, 0x8000_0000, 512),
        );
        disk.put_sector(ROOT_LBA, &root);
        let fs = FatFs::open_at(&disk, 0, TOTAL_SECTORS).unwrap();
        assert!(fs.list_directory(&disk, 0).unwrap().is_empty());
        assert_eq!(
            fs.cluster_to_lba(0x8000_0000).unwrap_err(),
            FsError::Corrupt
        );
        let fake = FsEntry::new(
            String::from("x"),
            String::from("x"),
            false,
            512,
            file_node(0x8000_0000),
        );
        let mut reader = FileSystem::open(&fs, &disk, &fake).unwrap();
        let mut buf = [0u8; 512];
        assert_eq!(reader.read(&disk, &mut buf).unwrap_err(), FsError::Corrupt);
    }

    #[test]
    fn rejects_geometry_overflow_and_oversized_image_read() {
        let mut disk = image();
        let mut boot = disk.sector(0);
        boot[16] = 2;
        boot[36..40].copy_from_slice(&0x8000_0000u32.to_le_bytes());
        boot[22..24].copy_from_slice(&0u16.to_le_bytes());
        disk.put_sector(0, &boot);
        assert!(FatFs::open_at(&disk, 0, TOTAL_SECTORS).is_err());

        let mut disk = image();
        set_fat16(&mut disk, 2, 0xFFFF);
        let mut root = [0u8; SECTOR];
        put_root_entry(
            &mut root,
            0,
            &short_entry(b"BIG     BIN", 0x20, 2, 0xFFFF_FFFF),
        );
        disk.put_sector(ROOT_LBA, &root);
        let fs = FatFs::open_at(&disk, 0, TOTAL_SECTORS).unwrap();
        assert_eq!(
            fs.read_file_path_limited(&disk, "\\BIG.BIN", 2048)
                .unwrap_err(),
            FsError::BufferTooSmall
        );
    }
}
