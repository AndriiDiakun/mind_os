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

                fn read_sectors(
                    &self,
                    start_lba: u32,
                    count: u32,
                    buf: &mut [u8],
                ) -> Result<(), FsError> {
                    if buf.len() < count as usize * SECTOR_SIZE {
                        return Err(FsError::BufferTooSmall);
                    }
                    for index in 0..count {
                        let offset = index as usize * SECTOR_SIZE;
                        self.read_sector(
                            start_lba + index,
                            &mut buf[offset..offset + SECTOR_SIZE],
                        )?;
                    }
                    Ok(())
                }

                fn write_sectors(
                    &self,
                    start_lba: u32,
                    count: u32,
                    buf: &[u8],
                ) -> Result<(), FsError> {
                    if buf.len() < count as usize * SECTOR_SIZE {
                        return Err(FsError::BufferTooSmall);
                    }
                    for index in 0..count {
                        let offset = index as usize * SECTOR_SIZE;
                        self.write_sector(
                            start_lba + index,
                            &buf[offset..offset + SECTOR_SIZE],
                        )?;
                    }
                    Ok(())
                }

                fn sync(&self) {}
            }
        }
    }

    pub mod fs {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum FsError {
            BadSignature,
            NotFat,
            SectorSize,
            ReadError,
            WriteError,
            ReadOnly,
            ReadOnlyFs,
            UnsupportedFs,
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
            NotFound,
            DirNotFound,
        }

        pub mod detect {
            #[derive(Clone, Copy, PartialEq, Eq, Debug)]
            pub enum FsKind {
                Fat,
                Ntfs,
                ExFat,
                Unknown,
            }
        }

        pub mod entry {
            use alloc::string::String;

            pub type NodeId = u64;

            #[derive(Clone, Debug)]
            pub struct FsEntry {
                pub name: String,
                pub short_name: String,
                pub is_dir: bool,
                pub size: u64,
                pub node: NodeId,
            }

            impl FsEntry {
                pub fn new(
                    name: String,
                    short_name: String,
                    is_dir: bool,
                    size: u64,
                    node: NodeId,
                ) -> Self {
                    Self {
                        name,
                        short_name,
                        is_dir,
                        size,
                        node,
                    }
                }
            }
        }

        pub mod unicode {
            use alloc::string::String;
            use alloc::vec::Vec;

            pub fn utf16_to_string(units: &[u16]) -> String {
                String::from_utf16_lossy(units)
            }

            pub fn string_to_utf16(text: &str) -> Vec<u16> {
                text.encode_utf16().collect()
            }
        }

        pub mod volume {
            use alloc::boxed::Box;
            use alloc::vec::Vec;
            use crate::kernel::drivers::block::BlockDevice;
            use crate::kernel::fs::detect::FsKind;
            use crate::kernel::fs::entry::{FsEntry, NodeId};
            use crate::kernel::fs::FsError;

            pub trait FileReader {
                fn size(&self) -> u64;
                fn read(
                    &mut self,
                    drive: &dyn BlockDevice,
                    buf: &mut [u8],
                ) -> Result<usize, FsError>;
                fn read_at(
                    &mut self,
                    drive: &dyn BlockDevice,
                    offset: u64,
                    buf: &mut [u8],
                ) -> Result<usize, FsError>;
            }

            pub trait FileWriter {
                fn write(
                    &mut self,
                    drive: &dyn BlockDevice,
                    buf: &[u8],
                ) -> Result<usize, FsError>;
                fn reserve(
                    &mut self,
                    _drive: &dyn BlockDevice,
                    _size: u64,
                ) -> Result<(), FsError> {
                    Ok(())
                }
                fn finish(&mut self, drive: &dyn BlockDevice) -> Result<(), FsError>;
            }

            pub trait FileSystem {
                fn kind(&self) -> FsKind;
                fn is_writable(&self) -> bool {
                    false
                }
                fn root(&self) -> NodeId;
                fn lookup(
                    &self,
                    drive: &dyn BlockDevice,
                    dir: NodeId,
                    name: &str,
                ) -> Result<FsEntry, FsError>;
                fn read_dir(
                    &self,
                    drive: &dyn BlockDevice,
                    dir: NodeId,
                ) -> Result<Vec<FsEntry>, FsError>;
                fn open(
                    &self,
                    drive: &dyn BlockDevice,
                    entry: &FsEntry,
                ) -> Result<Box<dyn FileReader>, FsError>;
                fn write_file(
                    &self,
                    _drive: &dyn BlockDevice,
                    _dir: NodeId,
                    _name: &str,
                    _data: &[u8],
                ) -> Result<(), FsError> {
                    Err(FsError::ReadOnlyFs)
                }
                fn create_writer(
                    &self,
                    _drive: &dyn BlockDevice,
                    _dir: NodeId,
                    _name: &str,
                ) -> Result<Box<dyn FileWriter>, FsError> {
                    Err(FsError::ReadOnlyFs)
                }
                fn create_dir(
                    &self,
                    _drive: &dyn BlockDevice,
                    _dir: NodeId,
                    _name: &str,
                ) -> Result<NodeId, FsError> {
                    Err(FsError::ReadOnlyFs)
                }
                fn delete_file(
                    &self,
                    _drive: &dyn BlockDevice,
                    _dir: NodeId,
                    _name: &str,
                ) -> Result<(), FsError> {
                    Err(FsError::ReadOnlyFs)
                }
                fn delete_dir(
                    &self,
                    _drive: &dyn BlockDevice,
                    _dir: NodeId,
                    _name: &str,
                ) -> Result<(), FsError> {
                    Err(FsError::ReadOnlyFs)
                }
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
        }
    }
}

#[path = "../src/kernel/fs/exfat/mod.rs"]
mod exfat;

#[path = "../src/kernel/fs/path.rs"]
mod path;

#[path = "../src/kernel/fs/context.rs"]
mod context;

#[cfg(test)]
mod tests {
    use alloc::format;
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::cell::RefCell;
    use crate::exfat::ExFat;
    use crate::kernel::drivers::block::BlockDevice;
    use crate::kernel::fs::detect::FsKind;
    use crate::kernel::fs::volume::FileSystem;
    use crate::kernel::fs::FsError;
    use crate::context::format_path;
    use crate::path::{ensure_dir, parse, resolve, split_parent};

    const SECTORS: u32 = 128;
    const CLUSTER_COUNT: u32 = 64;
    const ROOT_CLUSTER: u32 = 2;
    const BITMAP_CLUSTER: u32 = 3;
    const UPCASE_CLUSTER: u32 = 4;
    const HEAP_LBA: u32 = 2;

    struct MemDisk {
        data: RefCell<Vec<u8>>,
    }

    impl MemDisk {
        fn new(sectors: u32) -> Self {
            Self {
                data: RefCell::new(vec![0u8; sectors as usize * 512]),
            }
        }

        fn sector(&self, lba: u32) -> [u8; 512] {
            let data = self.data.borrow();
            let start = lba as usize * 512;
            let mut buf = [0u8; 512];
            buf.copy_from_slice(&data[start..start + 512]);
            buf
        }

        fn cluster_sector(&self, cluster: u32) -> [u8; 512] {
            self.sector(HEAP_LBA + cluster - 2)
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
            (self.data.borrow().len() / 512) as u32
        }

        fn read_sector(&self, lba: u32, buf: &mut [u8]) -> Result<(), FsError> {
            let data = self.data.borrow();
            let start = lba as usize * 512;
            if start + 512 > data.len() {
                return Err(FsError::ReadError);
            }
            buf[..512].copy_from_slice(&data[start..start + 512]);
            Ok(())
        }

        fn write_sector(&self, lba: u32, buf: &[u8]) -> Result<(), FsError> {
            let mut data = self.data.borrow_mut();
            let start = lba as usize * 512;
            if start + 512 > data.len() {
                return Err(FsError::WriteError);
            }
            data[start..start + 512].copy_from_slice(&buf[..512]);
            Ok(())
        }
    }

    fn build_image() -> MemDisk {
        build_image_sized(CLUSTER_COUNT, 0, SECTORS)
    }

    fn build_image_with(clusters: u32) -> MemDisk {
        build_image_sized(clusters, 0, SECTORS)
    }

    fn build_image_sized(clusters: u32, shift: u8, sectors: u32) -> MemDisk {
        let per_cluster = 1u32 << shift;
        let disk = MemDisk::new(sectors);

        let mut boot = [0u8; 512];
        boot[3..11].copy_from_slice(b"EXFAT   ");
        boot[72..80].copy_from_slice(
            &(HEAP_LBA as u64 + clusters as u64 * per_cluster as u64).to_le_bytes(),
        );
        boot[80..84].copy_from_slice(&1u32.to_le_bytes());
        boot[84..88].copy_from_slice(&1u32.to_le_bytes());
        boot[88..92].copy_from_slice(&HEAP_LBA.to_le_bytes());
        boot[92..96].copy_from_slice(&clusters.to_le_bytes());
        boot[96..100].copy_from_slice(&ROOT_CLUSTER.to_le_bytes());
        boot[106..108].copy_from_slice(&0u16.to_le_bytes());
        boot[108] = 9;
        boot[109] = shift;
        boot[110] = 1;
        boot[510] = 0x55;
        boot[511] = 0xAA;
        disk.write_sector(0, &boot).unwrap();

        let mut fat = [0u8; 512];
        fat[0..4].copy_from_slice(&0xFFFF_FFF8u32.to_le_bytes());
        fat[4..8].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        fat[8..12].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        disk.write_sector(1, &fat).unwrap();

        let mut root = [0u8; 512];
        root[0] = 0x81;
        root[20..24].copy_from_slice(&BITMAP_CLUSTER.to_le_bytes());
        root[24..32].copy_from_slice(&((clusters as u64 + 7) / 8).to_le_bytes());
        root[32] = 0x82;
        root[52..56].copy_from_slice(&UPCASE_CLUSTER.to_le_bytes());
        root[56..64].copy_from_slice(&256u64.to_le_bytes());
        disk.write_sector(HEAP_LBA, &root).unwrap();

        let mut bitmap = [0u8; 512];
        bitmap[0] = 0b0000_0111;
        disk
            .write_sector(HEAP_LBA + (BITMAP_CLUSTER - 2) * per_cluster, &bitmap)
            .unwrap();

        let mut upcase = [0u8; 512];
        for unit in 0..128u16 {
            let value = if (b'a' as u16..=b'z' as u16).contains(&unit) {
                unit - 32
            } else {
                unit
            };
            let at = unit as usize * 2;
            upcase[at..at + 2].copy_from_slice(&value.to_le_bytes());
        }
        disk
            .write_sector(HEAP_LBA + (UPCASE_CLUSTER - 2) * per_cluster, &upcase)
            .unwrap();

        disk
    }

    fn mount(disk: &MemDisk) -> ExFat {
        ExFat::open_at(disk, 0, disk.sectors()).unwrap()
    }

    fn read_file(fs: &ExFat, disk: &MemDisk, dir: u64, name: &str) -> Vec<u8> {
        let entry = fs.lookup(disk, dir, name).unwrap();
        let mut reader = fs.open(disk, &entry).unwrap();
        let mut data = vec![0u8; entry.size as usize];
        let got = reader.read(disk, &mut data).unwrap();
        data.truncate(got);
        data
    }

    fn set_checksum(sector: &[u8], at: usize, count: usize) -> u16 {
        let mut sum = 0u16;
        for index in 0..count {
            for offset in 0..32 {
                if index == 0 && (offset == 2 || offset == 3) {
                    continue;
                }
                sum = (sum >> 1) | ((sum & 1) << 15);
                sum = sum.wrapping_add(sector[at + index * 32 + offset] as u16);
            }
        }
        sum
    }

    fn patch_root_file(
        disk: &MemDisk,
        at: usize,
        first_cluster: Option<u32>,
        data_len: u64,
        flags: u8,
    ) {
        let mut root = disk.sector(HEAP_LBA);
        let count = 1 + root[at + 1] as usize;
        let stream = at + 32;
        root[stream + 1] = flags;
        root[stream + 8..stream + 16].copy_from_slice(&data_len.to_le_bytes());
        if let Some(cluster) = first_cluster {
            root[stream + 20..stream + 24].copy_from_slice(&cluster.to_le_bytes());
        }
        root[stream + 24..stream + 32].copy_from_slice(&data_len.to_le_bytes());
        let checksum = set_checksum(&root, at, count);
        root[at + 2..at + 4].copy_from_slice(&checksum.to_le_bytes());
        disk.write_sector(HEAP_LBA, &root).unwrap();
    }

    fn set_fat_entry(disk: &MemDisk, cluster: u32, value: u32) {
        let mut fat = disk.sector(1);
        let at = cluster as usize * 4;
        fat[at..at + 4].copy_from_slice(&value.to_le_bytes());
        disk.write_sector(1, &fat).unwrap();
    }

    #[test]
    fn rejects_oversized_and_cyclic_exfat_metadata() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        fs.write_file(&disk, root, "bad.bin", b"x").unwrap();
        patch_root_file(&disk, 64, None, 1u64 << 30, 0x01);
        assert_eq!(
            fs.lookup(&disk, root, "bad.bin").unwrap_err(),
            FsError::Corrupt
        );
        assert_eq!(
            fs.delete_file(&disk, root, "bad.bin").unwrap_err(),
            FsError::Corrupt
        );

        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        fs.write_file(&disk, root, "cycle.bin", &vec![b'A'; 1024]).unwrap();
        set_fat_entry(&disk, 5, 5);
        patch_root_file(&disk, 64, Some(5), 2048, 0x01);
        let entry = fs.lookup(&disk, root, "cycle.bin").unwrap();
        let mut reader = fs.open(&disk, &entry).unwrap();
        assert_eq!(
            reader.read_at(&disk, 1536, &mut [0u8; 1]).unwrap_err(),
            FsError::Corrupt
        );
        assert_eq!(
            fs.delete_file(&disk, root, "cycle.bin").unwrap_err(),
            FsError::Corrupt
        );

        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        fs.write_file(&disk, root, "span.bin", b"x").unwrap();
        patch_root_file(&disk, 64, Some(65), 32_768, 0x03);
        assert_eq!(
            fs.delete_file(&disk, root, "span.bin").unwrap_err(),
            FsError::Corrupt
        );

        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        fs.write_file(&disk, root, "dec.bin", &vec![b'B'; 1024]).unwrap();
        set_fat_entry(&disk, 5, 0xFFFF_FFFF);
        set_fat_entry(&disk, 20, 5);
        patch_root_file(&disk, 64, Some(20), 1024, 0x01);
        fs.delete_file(&disk, root, "dec.bin").unwrap();

        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        fs.write_file(&disk, root, "pair.bin", &vec![b'C'; 1024]).unwrap();
        set_fat_entry(&disk, 5, 6);
        set_fat_entry(&disk, 6, 5);
        patch_root_file(&disk, 64, Some(5), 4096, 0x01);
        assert_eq!(
            fs.delete_file(&disk, root, "pair.bin").unwrap_err(),
            FsError::Corrupt
        );
    }

    #[test]
    fn mounts_empty_volume() {
        let disk = build_image();
        let fs = mount(&disk);
        assert_eq!(fs.kind(), FsKind::ExFat);
        assert!(fs.is_writable());
        assert!(fs.read_dir(&disk, fs.root()).unwrap().is_empty());
        assert_eq!(crate::exfat::volume_label_at(&disk, 0), None);
    }

    #[test]
    fn reads_volume_label() {
        let disk = build_image();
        let mut root = disk.sector(HEAP_LBA);
        root[64] = 0x83;
        root[65] = 4;
        for (index, unit) in "DATA".encode_utf16().enumerate() {
            let at = 66 + index * 2;
            root[at..at + 2].copy_from_slice(&unit.to_le_bytes());
        }
        disk.write_sector(HEAP_LBA, &root).unwrap();
        assert_eq!(crate::exfat::volume_label_at(&disk, 0).as_deref(), Some("DATA"));
    }

    #[test]
    fn rejects_bad_boot_sector() {
        let disk = build_image();
        let mut boot = disk.sector(0);
        boot[3] = b'X';
        disk.write_sector(0, &boot).unwrap();
        assert_eq!(ExFat::open_at(&disk, 0, SECTORS).err(), Some(FsError::NotFat));

        let disk = build_image();
        let mut boot = disk.sector(0);
        boot[510] = 0;
        disk.write_sector(0, &boot).unwrap();
        assert_eq!(
            ExFat::open_at(&disk, 0, SECTORS).err(),
            Some(FsError::BadSignature)
        );
    }

    #[test]
    fn writes_and_reads_file() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        fs.write_file(&disk, root, "hello.txt", b"hello exfat").unwrap();

        let entries = fs.read_dir(&disk, root).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "hello.txt");
        assert!(!entries[0].is_dir);
        assert_eq!(entries[0].size, 11);

        assert_eq!(read_file(&fs, &disk, root, "HELLO.TXT"), b"hello exfat");

        let bitmap = disk.sector(HEAP_LBA + BITMAP_CLUSTER - 2);
        assert_eq!(bitmap[0], 0x0F);
        let data = disk.cluster_sector(5);
        assert_eq!(&data[..11], b"hello exfat");

        let root_sector = disk.sector(HEAP_LBA);
        assert_eq!(root_sector[64], 0x85);
        assert_eq!(root_sector[65], 2);
    }

    #[test]
    fn overwrite_shrinks_allocation() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        fs.write_file(&disk, root, "big.bin", &vec![b'A'; 2000]).unwrap();
        let bitmap = disk.sector(HEAP_LBA + BITMAP_CLUSTER - 2);
        assert_eq!(bitmap[0], 0x7F);

        fs.write_file(&disk, root, "big.bin", b"small").unwrap();
        let bitmap = disk.sector(HEAP_LBA + BITMAP_CLUSTER - 2);
        assert_eq!(bitmap[0], 0x0F);

        let entry = fs.lookup(&disk, root, "big.bin").unwrap();
        assert_eq!(entry.size, 5);
        assert_eq!(read_file(&fs, &disk, root, "big.bin"), b"small");
    }

    #[test]
    fn streams_file_in_chunks() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        let payload: Vec<u8> = (0..3000u32).map(|value| (value % 251) as u8).collect();
        let mut writer = fs.create_writer(&disk, root, "stream.bin").unwrap();
        for chunk in payload.chunks(700) {
            assert_eq!(writer.write(&disk, chunk).unwrap(), chunk.len());
        }
        writer.finish(&disk).unwrap();

        let entry = fs.lookup(&disk, root, "stream.bin").unwrap();
        assert_eq!(entry.size, payload.len() as u64);
        assert_eq!(read_file(&fs, &disk, root, "stream.bin"), payload);

        let bitmap = disk.sector(HEAP_LBA + BITMAP_CLUSTER - 2);
        assert_eq!(bitmap[0], 0xFF);
        assert_eq!(bitmap[1], 0x01);
        let root_sector = disk.sector(HEAP_LBA);
        assert_eq!(root_sector[97] & 0x03, 0x03);
    }

    #[test]
    fn stream_overwrite_frees_tail() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        let mut writer = fs.create_writer(&disk, root, "big.bin").unwrap();
        writer.write(&disk, &vec![b'A'; 3000]).unwrap();
        writer.finish(&disk).unwrap();
        assert_eq!(disk.sector(HEAP_LBA + BITMAP_CLUSTER - 2)[0], 0xFF);

        let mut writer = fs.create_writer(&disk, root, "big.bin").unwrap();
        writer.write(&disk, b"small").unwrap();
        writer.finish(&disk).unwrap();

        assert_eq!(disk.sector(HEAP_LBA + BITMAP_CLUSTER - 2)[0], 0x0F);
        let entry = fs.lookup(&disk, root, "big.bin").unwrap();
        assert_eq!(entry.size, 5);
        assert_eq!(read_file(&fs, &disk, root, "big.bin"), b"small");
    }

    #[test]
    fn stream_reserve_preallocates() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        let mut writer = fs.create_writer(&disk, root, "reserved.bin").unwrap();
        writer.reserve(&disk, 2048).unwrap();
        assert_eq!(disk.sector(HEAP_LBA + BITMAP_CLUSTER - 2)[0], 0x7F);
        assert_eq!(fs.lookup(&disk, root, "reserved.bin").unwrap().size, 0);

        let payload = vec![0x5Au8; 2048];
        writer.write(&disk, &payload).unwrap();
        writer.finish(&disk).unwrap();

        assert_eq!(disk.sector(HEAP_LBA + BITMAP_CLUSTER - 2)[0], 0x7F);
        assert_eq!(read_file(&fs, &disk, root, "reserved.bin"), payload);
    }

    #[test]
    fn stream_links_fragmented_chain() {
        let disk = build_image_with(16);
        let fs = mount(&disk);
        let root = fs.root();
        fs.write_file(&disk, root, "pair.bin", &vec![0u8; 1024]).unwrap();
        let mut names = Vec::new();
        for index in 0..20 {
            let name = format!("f{index}");
            match fs.write_file(&disk, root, &name, &[0u8; 512]) {
                Ok(()) => names.push(name),
                Err(FsError::NoSpace) => break,
                Err(other) => panic!("unexpected error {other:?}"),
            }
        }
        assert!(names.len() >= 4);
        let bitmap = disk.sector(HEAP_LBA + BITMAP_CLUSTER - 2);
        assert_eq!(bitmap[0], 0xFF);
        assert_eq!(bitmap[1], 0xFF);

        fs.delete_file(&disk, root, "pair.bin").unwrap();
        fs.delete_file(&disk, root, names.last().unwrap()).unwrap();

        let payload: Vec<u8> = (0..1536u32).map(|value| (value % 251) as u8).collect();
        let mut writer = fs.create_writer(&disk, root, "frag.bin").unwrap();
        writer.write(&disk, &payload).unwrap();
        writer.finish(&disk).unwrap();

        assert_eq!(read_file(&fs, &disk, root, "frag.bin"), payload);
        let bitmap = disk.sector(HEAP_LBA + BITMAP_CLUSTER - 2);
        assert_eq!(bitmap[0], 0xFF);
        assert_eq!(bitmap[1], 0xFF);
    }

    #[test]
    fn stream_backfills_fat_after_fragmentation() {
        let shift = 8u8;
        let clusters = 126u32;
        let sectors = HEAP_LBA + clusters * (1 << shift);
        let disk = build_image_sized(clusters, shift, sectors);
        let bitmap_lba = HEAP_LBA + (BITMAP_CLUSTER - 2) * (1 << shift);
        let mut bitmap = disk.sector(bitmap_lba);
        let bit = 69 - 2;
        bitmap[(bit / 8) as usize] |= 1 << (bit % 8);
        disk.write_sector(bitmap_lba, &bitmap).unwrap();

        let fs = mount(&disk);
        let root = fs.root();
        let cluster_bytes = (1u64 << shift) * 512;
        let mut writer = fs.create_writer(&disk, root, "big.bin").unwrap();
        writer.reserve(&disk, 100 * cluster_bytes).unwrap();

        let fat = disk.sector(1);
        let link = |cluster: u32| {
            let at = cluster as usize * 4;
            u32::from_le_bytes(fat[at..at + 4].try_into().unwrap())
        };
        for cluster in 5..68 {
            assert_eq!(link(cluster), cluster + 1);
        }
        assert_eq!(link(68), 70);
        for cluster in 70..105 {
            assert_eq!(link(cluster), cluster + 1);
        }
        assert_eq!(link(105), 0xFFFF_FFFF);

        let payload = vec![0x5Au8; cluster_bytes as usize];
        writer.write(&disk, &payload).unwrap();
        writer.finish(&disk).unwrap();

        let fat = disk.sector(1);
        let link = |cluster: u32| {
            let at = cluster as usize * 4;
            u32::from_le_bytes(fat[at..at + 4].try_into().unwrap())
        };
        assert_eq!(link(5), 0xFFFF_FFFF);
        let bitmap = disk.sector(bitmap_lba);
        assert_eq!(bitmap[0], 0x0F);
        assert_eq!(bitmap[8], 0x08);
        assert_eq!(read_file(&fs, &disk, root, "big.bin"), payload);
        let root_sector = disk.sector(HEAP_LBA);
        assert_eq!(root_sector[97] & 0x03, 0x01);
    }

    #[test]
    fn stream_overwrite_fragmented_shorter() {
        let disk = build_image_with(8);
        let bitmap_lba = HEAP_LBA + BITMAP_CLUSTER - 2;
        let mut bitmap = disk.sector(bitmap_lba);
        for cluster in [6u32, 8] {
            let bit = cluster - 2;
            bitmap[(bit / 8) as usize] |= 1 << (bit % 8);
        }
        disk.write_sector(bitmap_lba, &bitmap).unwrap();

        let fs = mount(&disk);
        let root = fs.root();
        let payload: Vec<u8> = (0..1536u32).map(|value| (value % 251) as u8).collect();
        let mut writer = fs.create_writer(&disk, root, "frag.bin").unwrap();
        writer.write(&disk, &payload).unwrap();
        writer.finish(&disk).unwrap();
        assert_eq!(read_file(&fs, &disk, root, "frag.bin"), payload);
        assert_eq!(disk.sector(bitmap_lba)[0], 0xFF);
        let fat = disk.sector(1);
        let link = |cluster: u32| {
            let at = cluster as usize * 4;
            u32::from_le_bytes(fat[at..at + 4].try_into().unwrap())
        };
        assert_eq!(link(5), 7);
        assert_eq!(link(7), 9);
        assert_eq!(link(9), 0xFFFF_FFFF);

        let small = vec![0x33u8; 512];
        let mut writer = fs.create_writer(&disk, root, "frag.bin").unwrap();
        writer.write(&disk, &small).unwrap();
        writer.finish(&disk).unwrap();

        let fat = disk.sector(1);
        let link = |cluster: u32| {
            let at = cluster as usize * 4;
            u32::from_le_bytes(fat[at..at + 4].try_into().unwrap())
        };
        assert_eq!(link(5), 0xFFFF_FFFF);
        assert_eq!(disk.sector(bitmap_lba)[0], 0x5F);
        assert_eq!(read_file(&fs, &disk, root, "frag.bin"), small);
        let root_sector = disk.sector(HEAP_LBA);
        assert_eq!(root_sector[97] & 0x03, 0x01);
    }

    #[test]
    fn creates_directory_and_file_inside() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        let sub = fs.create_dir(&disk, root, "sub").unwrap();
        fs.write_file(&disk, sub, "inner.bin", b"inner").unwrap();

        let entries = fs.read_dir(&disk, sub).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "inner.bin");
        assert_eq!(read_file(&fs, &disk, sub, "inner.bin"), b"inner");

        let root_entries = fs.read_dir(&disk, root).unwrap();
        assert_eq!(root_entries.len(), 1);
        assert!(root_entries[0].is_dir);
        assert_eq!(root_entries[0].name, "sub");
    }

    #[test]
    fn deletes_empty_directory_and_rejects_non_empty() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        fs.create_dir(&disk, root, "empty").unwrap();
        fs.delete_dir(&disk, root, "empty").unwrap();
        assert_eq!(
            fs.lookup(&disk, root, "empty").unwrap_err(),
            FsError::NotFound
        );

        let sub = fs.create_dir(&disk, root, "sub").unwrap();
        fs.write_file(&disk, sub, "inner.bin", b"inner").unwrap();
        assert_eq!(
            fs.delete_dir(&disk, root, "sub").unwrap_err(),
            FsError::DirNotEmpty
        );

        fs.write_file(&disk, root, "file.bin", b"x").unwrap();
        assert_eq!(
            fs.delete_dir(&disk, root, "file.bin").unwrap_err(),
            FsError::NotDir
        );
        assert_eq!(
            fs.delete_dir(&disk, root, "missing").unwrap_err(),
            FsError::NotFound
        );
    }

    #[test]
    fn extends_directory_across_clusters() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        let sub = fs.create_dir(&disk, root, "many").unwrap();
        for index in 0..40 {
            let name = format!("file_{index:02}_longname.txt");
            let data = format!("payload {index}");
            fs.write_file(&disk, sub, &name, data.as_bytes()).unwrap();
        }

        let entries = fs.read_dir(&disk, sub).unwrap();
        assert_eq!(entries.len(), 40);
        for index in 0..40 {
            let name = format!("file_{index:02}_longname.txt");
            let expected = format!("payload {index}");
            assert_eq!(read_file(&fs, &disk, sub, &name), expected.as_bytes());
        }
    }

    #[test]
    fn handles_maximum_name_length() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        let name: String = core::iter::repeat('a').take(255).collect();
        fs.write_file(&disk, root, &name, b"long").unwrap();
        assert_eq!(read_file(&fs, &disk, root, &name), b"long");
    }

    #[test]
    fn rejects_invalid_and_existing_names() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        assert_eq!(
            fs.write_file(&disk, root, "bad:name", b"x").unwrap_err(),
            FsError::InvalidName
        );
        assert_eq!(
            fs.write_file(&disk, root, "trail.", b"x").unwrap_err(),
            FsError::InvalidName
        );
        assert_eq!(
            fs.write_file(&disk, root, "   ", b"x").unwrap_err(),
            FsError::InvalidName
        );

        fs.create_dir(&disk, root, "folder").unwrap();
        assert_eq!(
            fs.write_file(&disk, root, "folder", b"x").unwrap_err(),
            FsError::Exists
        );
        assert_eq!(
            fs.create_dir(&disk, root, "folder").unwrap_err(),
            FsError::Exists
        );
    }

    #[test]
    fn creates_empty_file() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        fs.write_file(&disk, root, "empty.bin", b"").unwrap();
        let entry = fs.lookup(&disk, root, "empty.bin").unwrap();
        assert_eq!(entry.size, 0);
        assert!(read_file(&fs, &disk, root, "empty.bin").is_empty());
        let bitmap = disk.sector(HEAP_LBA + BITMAP_CLUSTER - 2);
        assert_eq!(bitmap[0], 0x07);
    }

    #[test]
    fn fills_volume_to_last_cluster() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        let payload = [0x5Au8; 512];
        let mut written = 0usize;
        for index in 0..200 {
            let name = format!("f{index:03}");
            match fs.write_file(&disk, root, &name, &payload) {
                Ok(()) => written += 1,
                Err(FsError::NoSpace) => break,
                Err(other) => panic!("unexpected error {other:?}"),
            }
        }
        assert!(written >= 40);
        assert_eq!(
            fs.write_file(&disk, root, "extra", &payload).unwrap_err(),
            FsError::NoSpace
        );
        let sample = format!("f{:03}", written / 2);
        assert_eq!(read_file(&fs, &disk, root, &sample), payload.to_vec());
        let bitmap = disk.sector(HEAP_LBA + BITMAP_CLUSTER - 2);
        let used: u32 = bitmap[..8].iter().map(|byte| byte.count_ones()).sum();
        assert!(used >= 50);
    }

    #[test]
    fn parses_paths() {
        let spec = parse("  C:\\dir/sub\\\\file.txt ");
        assert_eq!(spec.drive, Some(2));
        assert!(spec.absolute);
        assert_eq!(spec.segments, vec!["dir", "sub", "file.txt"]);
        assert!(!spec.trailing_sep);

        let spec = parse("a/./b/../c/");
        assert_eq!(spec.drive, None);
        assert!(!spec.absolute);
        assert_eq!(spec.segments, vec!["a", "b", "..", "c"]);
        assert!(spec.trailing_sep);

        let spec = parse("\\");
        assert!(spec.absolute);
        assert!(spec.segments.is_empty());
        assert!(spec.trailing_sep);

        let spec = parse("");
        assert!(!spec.absolute);
        assert!(spec.segments.is_empty());
        assert!(!spec.trailing_sep);
    }

    #[test]
    fn splits_parent_and_name() {
        let (parent, name) = split_parent(&parse("docs/notes/readme.txt")).unwrap();
        assert_eq!(name, "readme.txt");
        assert_eq!(parent.segments, vec!["docs", "notes"]);
        assert!(!parent.absolute);

        let (parent, name) = split_parent(&parse("C:\\file.bin")).unwrap();
        assert_eq!(name, "file.bin");
        assert_eq!(parent.drive, Some(2));
        assert!(parent.absolute);
        assert!(parent.segments.is_empty());

        assert!(split_parent(&parse("..")).is_none());
        assert!(split_parent(&parse("")).is_none());
    }

    #[test]
    fn resolves_and_creates_nested_paths() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();

        let created = ensure_dir(&fs, &disk, root, &[], &parse("docs/notes")).unwrap();
        assert_eq!(format_path(0, &created.stack), "A:\\docs\\notes\\");
        assert!(fs.read_dir(&disk, created.dir).unwrap().is_empty());

        let again = ensure_dir(&fs, &disk, root, &[], &parse("docs/notes")).unwrap();
        assert_eq!(format_path(0, &again.stack), "A:\\docs\\notes\\");

        fs.write_file(&disk, again.dir, "readme.txt", b"nested").unwrap();

        assert_eq!(
            resolve(&fs, &disk, root, &[], &parse("docs/notes/readme.txt")).err(),
            Some(FsError::DirNotFound)
        );

        let parent = resolve(&fs, &disk, root, &[], &parse("docs/notes/")).unwrap();
        assert_eq!(format_path(0, &parent.stack), "A:\\docs\\notes\\");
        assert_eq!(read_file(&fs, &disk, parent.dir, "readme.txt"), b"nested");

        let one_up = resolve(&fs, &disk, parent.dir, &parent.stack, &parse("..")).unwrap();
        assert_eq!(format_path(0, &one_up.stack), "A:\\docs\\");
        assert_eq!(one_up.dir, parent.stack[1].1);

        let up = resolve(&fs, &disk, parent.dir, &parent.stack, &parse("../..")).unwrap();
        assert_eq!(up.dir, root);
        assert!(up.stack.is_empty());
        let deep = resolve(&fs, &disk, root, &[], &parse("docs/notes/")).unwrap();
        let back = resolve(&fs, &disk, deep.dir, &deep.stack, &parse("..")).unwrap();
        assert_eq!(format_path(0, &back.stack), "A:\\docs\\");
        let absolute = resolve(&fs, &disk, root, &[], &parse("\\docs\\notes\\")).unwrap();
        let back_absolute = resolve(&fs, &disk, absolute.dir, &absolute.stack, &parse("..")).unwrap();
        assert_eq!(format_path(0, &back_absolute.stack), "A:\\docs\\");

        let absolute = resolve(&fs, &disk, parent.dir, &parent.stack, &parse("\\docs")).unwrap();
        assert_eq!(format_path(0, &absolute.stack), "A:\\docs\\");

        let clamped = resolve(
            &fs,
            &disk,
            parent.dir,
            &parent.stack,
            &parse("../../../../../.."),
        )
        .unwrap();
        assert_eq!(clamped.dir, root);
        assert!(clamped.stack.is_empty());
    }

    #[test]
    fn rejects_directory_creation_through_file() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        fs.write_file(&disk, root, "plain.txt", b"x").unwrap();

        assert_eq!(
            ensure_dir(&fs, &disk, root, &[], &parse("plain.txt/sub")).err(),
            Some(FsError::Exists)
        );
    }

    #[test]
    fn dumps_image_for_python_validator() {
        let disk = build_image();
        let fs = mount(&disk);
        let root = fs.root();
        fs.write_file(&disk, root, "hello.txt", b"hello exfat").unwrap();
        let sub = fs.create_dir(&disk, root, "sub").unwrap();
        fs.write_file(&disk, sub, "inner.bin", b"inner").unwrap();
        let payload: Vec<u8> = (0..1500u32).map(|value| (value % 251) as u8).collect();
        let mut writer = fs.create_writer(&disk, root, "stream.bin").unwrap();
        for chunk in payload.chunks(400) {
            writer.write(&disk, chunk).unwrap();
        }
        writer.finish(&disk).unwrap();
        let data = disk.data.borrow();
        std::fs::create_dir_all("target").unwrap();
        std::fs::write("target/exfat_unit.img", data.as_slice()).unwrap();
    }
}
