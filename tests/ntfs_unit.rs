#![allow(dead_code)]

extern crate alloc;

mod kernel {
    pub mod drivers {
        pub mod block {
            use crate::kernel::fs::FsError;

            pub trait BlockDevice {
                fn read_sector(&self, lba: u32, buf: &mut [u8]) -> Result<(), FsError>;

                fn read_sectors(
                    &self,
                    start_lba: u32,
                    count: u32,
                    buf: &mut [u8],
                ) -> Result<(), FsError> {
                    if buf.len() < count as usize * 512 {
                        return Err(FsError::BufferTooSmall);
                    }
                    for i in 0..count {
                        let offset = i as usize * 512;
                        self.read_sector(start_lba + i, &mut buf[offset..offset + 512])?;
                    }
                    Ok(())
                }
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
            NotFound,
            DirNotFound,
            UnsupportedFeature,
            Corrupt,
            BufferTooSmall,
            ReadOnlyFs,
        }

        pub mod boot {
            include!("../src/kernel/fs/ntfs/boot.rs");
        }
        pub mod runlist {
            include!("../src/kernel/fs/ntfs/runlist.rs");
        }
        pub mod record {
            include!("../src/kernel/fs/ntfs/record.rs");
        }
        pub mod attr {
            include!("../src/kernel/fs/ntfs/attr.rs");
        }
        pub mod index {
            include!("../src/kernel/fs/ntfs/index.rs");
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
        }

        pub use crate::entry_impl as entry;
        pub use crate::ntfs_impl as ntfs;
        pub use crate::unicode_impl as unicode;
        pub use crate::volume_impl as volume;
    }

    pub mod utils {
        pub mod bootlog {
            pub fn log(_text: &str) {}
        }
    }
}

#[path = "../src/kernel/fs/entry.rs"]
pub mod entry_impl;

#[path = "../src/kernel/fs/ntfs/mod.rs"]
pub mod ntfs_impl;

#[path = "../src/kernel/fs/unicode.rs"]
pub mod unicode_impl;

#[path = "../src/kernel/fs/volume.rs"]
pub mod volume_impl;

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;
    use crate::kernel::drivers::block::BlockDevice;
    use crate::kernel::fs::boot;
    use crate::kernel::fs::index;
    use crate::kernel::fs::ntfs;
    use crate::kernel::fs::record;
    use crate::kernel::fs::runlist::{self, Run};
    use crate::kernel::fs::attr;
    use crate::kernel::fs::volume::FileSystem;
    use crate::kernel::fs::FsError;

    struct MemDisk {
        data: Vec<u8>,
    }

    impl MemDisk {
        fn new(sectors: u32) -> Self {
            Self {
                data: vec![0u8; sectors as usize * 512],
            }
        }

        fn fill(&mut self, lba: u32, value: u8) {
            let start = lba as usize * 512;
            self.data[start..start + 512].fill(value);
        }

        fn put(&mut self, offset: usize, bytes: &[u8]) {
            self.data[offset..offset + bytes.len()].copy_from_slice(bytes);
        }
    }

    impl BlockDevice for MemDisk {
        fn read_sector(&self, lba: u32, buf: &mut [u8]) -> Result<(), FsError> {
            let start = lba as usize * 512;
            if start + 512 > self.data.len() {
                return Err(FsError::ReadError);
            }
            buf[..512].copy_from_slice(&self.data[start..start + 512]);
            Ok(())
        }
    }

    fn boot_sector() -> [u8; 512] {
        let mut sector = [0u8; 512];
        sector[3..11].copy_from_slice(b"NTFS    ");
        sector[11..13].copy_from_slice(&512u16.to_le_bytes());
        sector[13] = 8;
        sector[40..48].copy_from_slice(&4096u64.to_le_bytes());
        sector[48..56].copy_from_slice(&4u64.to_le_bytes());
        sector[64] = (-10i8) as u8;
        sector[68] = (-12i8) as u8;
        sector[510] = 0x55;
        sector[511] = 0xAA;
        sector
    }

    #[test]
    fn boot_parses_geometry() {
        let parsed = boot::parse(&boot_sector()).unwrap();
        assert_eq!(parsed.bytes_per_sector, 512);
        assert_eq!(parsed.cluster_size, 4096);
        assert_eq!(parsed.mft_lcn, 4);
        assert_eq!(parsed.mft_record_size, 1024);
        assert_eq!(parsed.index_record_size, 4096);
    }

    #[test]
    fn boot_rejects_foreign_oem() {
        let mut sector = boot_sector();
        sector[3..11].copy_from_slice(b"EXFAT   ");
        assert_eq!(boot::parse(&sector).unwrap_err(), FsError::NotFat);
    }

    #[test]
    fn boot_rejects_bad_signature() {
        let mut sector = boot_sector();
        sector[510] = 0;
        assert_eq!(boot::parse(&sector).unwrap_err(), FsError::BadSignature);
    }

    #[test]
    fn boot_rejects_minimum_negative_record_size() {
        let mut sector = boot_sector();
        sector[64] = 0x80;
        assert_eq!(boot::parse(&sector).unwrap_err(), FsError::Corrupt);
    }

    fn fixed_record(sector_size: u32) -> Vec<u8> {
        let size = sector_size as usize * 2;
        let mut buf = vec![0u8; size];
        buf[0..4].copy_from_slice(b"FILE");
        buf[4..6].copy_from_slice(&0x30u16.to_le_bytes());
        buf[6..8].copy_from_slice(&3u16.to_le_bytes());
        buf[0x30..0x32].copy_from_slice(&0xAAAAu16.to_le_bytes());
        buf[0x32..0x34].copy_from_slice(&0x1111u16.to_le_bytes());
        buf[0x34..0x36].copy_from_slice(&0x2222u16.to_le_bytes());
        let last = size - 2;
        buf[last..last + 2].copy_from_slice(&0xAAAAu16.to_le_bytes());
        buf[sector_size as usize - 2..sector_size as usize]
            .copy_from_slice(&0xAAAAu16.to_le_bytes());
        buf
    }

    #[test]
    fn fixup_restores_sector_tails() {
        let mut buf = fixed_record(512);
        record::apply_fixup(&mut buf, 512).unwrap();
        assert_eq!(u16::from_le_bytes([buf[510], buf[511]]), 0x1111);
        assert_eq!(u16::from_le_bytes([buf[1022], buf[1023]]), 0x2222);
    }

    #[test]
    fn fixup_rejects_broken_usn() {
        let mut buf = fixed_record(512);
        buf[510] = 0;
        assert_eq!(record::apply_fixup(&mut buf, 512).unwrap_err(), FsError::Corrupt);
    }

    #[test]
    fn fixup_rejects_wrong_count() {
        let mut buf = fixed_record(512);
        buf[6..8].copy_from_slice(&4u16.to_le_bytes());
        assert_eq!(record::apply_fixup(&mut buf, 512).unwrap_err(), FsError::Corrupt);
    }

    fn record_with_resident() -> Vec<u8> {
        let mut buf = fixed_record(512);
        buf[16..18].copy_from_slice(&7u16.to_le_bytes());
        buf[20..22].copy_from_slice(&56u16.to_le_bytes());
        buf[22..24].copy_from_slice(&0x0003u16.to_le_bytes());
        let attr = 56usize;
        buf[attr..attr + 4].copy_from_slice(&0x10u32.to_le_bytes());
        buf[attr + 4..attr + 8].copy_from_slice(&32u32.to_le_bytes());
        buf[attr + 16..attr + 20].copy_from_slice(&8u32.to_le_bytes());
        buf[attr + 20..attr + 22].copy_from_slice(&24u16.to_le_bytes());
        buf[attr + 24..attr + 32].copy_from_slice(b"metadata");
        buf[88..92].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        buf[24..28].copy_from_slice(&96u32.to_le_bytes());
        buf
    }

    #[test]
    fn record_reads_resident_attribute() {
        let mut buf = record_with_resident();
        let parsed = record::parse(&mut buf, 512).unwrap();
        assert_eq!(parsed.sequence, 7);
        assert!(parsed.is_in_use());
        assert!(parsed.is_dir());
        assert_eq!(parsed.base_ref, 0);
        assert_eq!(parsed.attrs.len(), 1);
        assert_eq!(parsed.attrs[0].kind, 0x10);
        assert_eq!(parsed.attrs[0].resident.as_deref(), Some(&b"metadata"[..]));
    }

    #[test]
    fn record_reads_non_resident_runs() {
        let mut buf = fixed_record(512);
        buf[16..18].copy_from_slice(&3u16.to_le_bytes());
        buf[20..22].copy_from_slice(&56u16.to_le_bytes());
        buf[22..24].copy_from_slice(&0x0001u16.to_le_bytes());
        let attr = 56usize;
        buf[attr..attr + 4].copy_from_slice(&0x80u32.to_le_bytes());
        buf[attr + 4..attr + 8].copy_from_slice(&72u32.to_le_bytes());
        buf[attr + 8] = 1;
        buf[attr + 16..attr + 24].copy_from_slice(&0u64.to_le_bytes());
        buf[attr + 24..attr + 32].copy_from_slice(&1u64.to_le_bytes());
        buf[attr + 32..attr + 34].copy_from_slice(&64u16.to_le_bytes());
        buf[attr + 40..attr + 48].copy_from_slice(&1024u64.to_le_bytes());
        buf[attr + 48..attr + 56].copy_from_slice(&1000u64.to_le_bytes());
        buf[attr + 56..attr + 64].copy_from_slice(&900u64.to_le_bytes());
        buf[attr + 64..attr + 68].copy_from_slice(&[0x11, 0x02, 0x03, 0x00]);
        buf[128..132].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        buf[24..28].copy_from_slice(&136u32.to_le_bytes());
        let parsed = record::parse(&mut buf, 512).unwrap();
        let data = parsed.attrs[0].non_resident.as_ref().unwrap();
        assert_eq!(data.data_size, 1000);
        assert_eq!(data.initialized_size, 900);
        assert_eq!(data.runs.len(), 1);
        assert_eq!(data.runs[0].vcn, 0);
        assert_eq!(data.runs[0].clusters, 2);
        assert_eq!(data.runs[0].lcn, Some(3));
    }

    fn file_name_bytes(name: &str, parent: u64, size: u64, flags: u32, namespace: u8) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let mut bytes = vec![0u8; 66 + units.len() * 2];
        bytes[0..8].copy_from_slice(&parent.to_le_bytes());
        bytes[48..56].copy_from_slice(&size.to_le_bytes());
        bytes[56..60].copy_from_slice(&flags.to_le_bytes());
        bytes[64] = units.len() as u8;
        bytes[65] = namespace;
        for (i, unit) in units.iter().enumerate() {
            bytes[66 + i * 2..68 + i * 2].copy_from_slice(&unit.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn file_name_decodes_units() {
        let bytes = file_name_bytes("model.gguf", 5, 4096, 0x20, 1);
        let parsed = attr::parse_file_name(&bytes).unwrap();
        assert_eq!(parsed.parent, 5);
        assert_eq!(parsed.size, 4096);
        assert_eq!(parsed.flags, 0x20);
        assert_eq!(parsed.namespace, 1);
        assert_eq!(String::from_utf16(&parsed.name).unwrap(), "model.gguf");
    }

    #[test]
    fn file_name_rejects_truncated_name() {
        let mut bytes = file_name_bytes("model.gguf", 5, 4096, 0x20, 1);
        bytes[64] = 20;
        assert_eq!(attr::parse_file_name(&bytes).unwrap_err(), FsError::Corrupt);
    }

    #[test]
    fn runlist_decodes_runs_and_sparse() {
        let bytes = [0x11, 0x02, 0x03, 0x01, 0x04, 0x11, 0x01, 0x05, 0x00];
        let runs = runlist::parse(&bytes, 0).unwrap();
        assert_eq!(runs.len(), 3);
        assert_eq!((runs[0].vcn, runs[0].clusters, runs[0].lcn), (0, 2, Some(3)));
        assert_eq!((runs[1].vcn, runs[1].clusters, runs[1].lcn), (2, 4, None));
        assert_eq!((runs[2].vcn, runs[2].clusters, runs[2].lcn), (6, 1, Some(8)));
    }

    #[test]
    fn runlist_applies_lowest_vcn() {
        let bytes = [0x11, 0x01, 0x02, 0x00];
        let runs = runlist::parse(&bytes, 10).unwrap();
        assert_eq!(runs[0].vcn, 10);
    }

    #[test]
    fn runlist_rejects_zero_length() {
        let bytes = [0x11, 0x00, 0x02, 0x00];
        assert_eq!(runlist::parse(&bytes, 0).unwrap_err(), FsError::Corrupt);
    }

    #[test]
    fn runlist_rejects_excess_runs() {
        let mut bytes = Vec::new();
        for _ in 0..2049 {
            bytes.extend_from_slice(&[0x11, 0x01, 0x01]);
        }
        assert_eq!(
            runlist::parse(&bytes, 0).unwrap_err(),
            FsError::BufferTooSmall
        );
    }

    #[test]
    fn runlist_reads_across_runs() {
        let mut disk = MemDisk::new(64);
        disk.fill(10, 0xA1);
        disk.fill(11, 0xA2);
        disk.fill(20, 0xB1);
        disk.fill(21, 0xB2);
        let runs = [
            Run { vcn: 0, clusters: 2, lcn: Some(10) },
            Run { vcn: 2, clusters: 2, lcn: None },
            Run { vcn: 4, clusters: 2, lcn: Some(20) },
        ];
        let mut buf = vec![0u8; 1200];
        let got = runlist::read_at(&disk, 0, 64, 512, &runs, 500, 6 * 512, &mut buf).unwrap();
        assert_eq!(got, 1200);
        assert_eq!(buf[0], 0xA1);
        assert_eq!(buf[12], 0xA2);
        assert_eq!(buf[523], 0xA2);
        assert_eq!(buf[524], 0);
        let mut tail = [0u8; 16];
        runlist::read_at(&disk, 0, 64, 512, &runs, 2048, 6 * 512, &mut tail).unwrap();
        assert_eq!(tail[0], 0xB1);
    }

    #[test]
    fn runlist_clamps_to_limit() {
        let disk = MemDisk::new(32);
        let runs = [Run { vcn: 0, clusters: 1, lcn: Some(2) }];
        let mut buf = [0u8; 700];
        let got = runlist::read_at(&disk, 0, 64, 512, &runs, 0, 100, &mut buf).unwrap();
        assert_eq!(got, 100);
    }

    #[test]
    fn runlist_rejects_wrapping_cluster_span() {
        let mut bytes = vec![0x08];
        bytes.extend_from_slice(&(1u64 << 52).to_le_bytes());
        bytes.push(0);
        let runs = runlist::parse(&bytes, 0).unwrap();
        assert_eq!(runs[0].clusters, 1u64 << 52);
        let disk = MemDisk::new(32);
        let mut buf = [0u8; 512];
        assert_eq!(
            runlist::read_at(&disk, 0, 32, CLUSTER as u32, &runs, 0, CLUSTER as u64, &mut buf)
                .unwrap_err(),
            FsError::Corrupt
        );
    }

    #[test]
    fn runlist_rejects_outside_partition() {
        let disk = MemDisk::new(64);
        let runs = [Run {
            vcn: 0,
            clusters: 2,
            lcn: Some(63),
        }];
        let mut buf = [0u8; 1024];
        assert_eq!(
            runlist::read_at(&disk, 0, 1, 512, &runs, 0, 1024, &mut buf).unwrap_err(),
            FsError::Corrupt
        );
    }

    #[test]
    fn runlist_rejects_wrapping_lcn_offset() {
        let disk = MemDisk::new(32);
        let runs = [Run {
            vcn: 0,
            clusters: 1,
            lcn: Some(i64::MAX as u64),
        }];
        let mut buf = [0u8; 512];
        assert_eq!(
            runlist::read_at(&disk, 0, 32, CLUSTER as u32, &runs, 0, CLUSTER as u64, &mut buf)
                .unwrap_err(),
            FsError::Corrupt
        );
    }

    #[test]
    fn runlist_rejects_zero_cluster_size() {
        let disk = MemDisk::new(32);
        let runs = [Run {
            vcn: 0,
            clusters: 1,
            lcn: None,
        }];
        let mut buf = [0u8; 16];
        assert_eq!(
            runlist::read_at(&disk, 0, 32, 0, &runs, 0, 16, &mut buf).unwrap_err(),
            FsError::Corrupt
        );
    }

    fn list_entry(kind: u32, lowest_vcn: u64, record: u64, sequence: u16) -> Vec<u8> {
        let mut entry = vec![0u8; 32];
        put_u32(&mut entry, 0, kind);
        put_u16(&mut entry, 4, 32);
        put_u64(&mut entry, 8, lowest_vcn);
        put_u64(&mut entry, 16, ((sequence as u64) << 48) | record);
        put_u16(&mut entry, 24, 1);
        entry
    }

    fn data_segment(lowest_vcn: u64, runs: &[Run], data_size: u64) -> record::Attribute {
        record::Attribute {
            kind: 0x80,
            name: Vec::new(),
            resident: None,
            non_resident: Some(record::NonResident {
                runs: runs.to_vec(),
                lowest_vcn,
                data_size,
                initialized_size: data_size,
            }),
        }
    }

    #[test]
    fn attribute_list_decodes_entries() {
        let mut bytes = list_entry(0x80, 0, 70, 7);
        bytes.extend_from_slice(&list_entry(0x80, 4, 71, 8));
        let entries = attr::parse_list(&bytes).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].kind, 0x80);
        assert_eq!(entries[0].lowest_vcn, 0);
        assert_eq!(entries[0].record, 70);
        assert_eq!(entries[0].sequence, 7);
        assert!(entries[0].name.is_empty());
        assert_eq!((entries[1].lowest_vcn, entries[1].record, entries[1].sequence), (4, 71, 8));
    }

    #[test]
    fn attribute_list_rejects_malformed_entries() {
        assert_eq!(attr::parse_list(&[0u8; 25]).unwrap_err(), FsError::Corrupt);
        let mut bytes = list_entry(0x80, 0, 70, 7);
        put_u16(&mut bytes, 4, 16);
        assert_eq!(attr::parse_list(&bytes).unwrap_err(), FsError::Corrupt);
        let mut bytes = list_entry(0x80, 0, 70, 7);
        put_u16(&mut bytes, 4, 64);
        assert_eq!(attr::parse_list(&bytes).unwrap_err(), FsError::Corrupt);
        let mut bytes = list_entry(0x80, 0, 70, 7);
        bytes[6] = 4;
        bytes[7] = 24;
        assert_eq!(attr::parse_list(&bytes).unwrap_err(), FsError::Corrupt);
        let mut bytes = list_entry(0x80, 0, 70, 7);
        bytes[6] = 8;
        bytes[7] = 28;
        assert_eq!(attr::parse_list(&bytes).unwrap_err(), FsError::Corrupt);
        let mut bytes = list_entry(0x80, 0, 70, 7);
        bytes.push(0);
        assert_eq!(attr::parse_list(&bytes).unwrap_err(), FsError::Corrupt);
    }

    #[test]
    fn attribute_list_rejects_excess_entries() {
        let entry = list_entry(0x80, 0, 70, 7);
        let mut bytes = Vec::new();
        for _ in 0..1025 {
            bytes.extend_from_slice(&entry);
        }
        assert_eq!(
            attr::parse_list(&bytes).unwrap_err(),
            FsError::BufferTooSmall
        );
    }

    #[test]
    fn merge_segments_joins_contiguous_runs() {
        let first = data_segment(0, &[Run { vcn: 0, clusters: 2, lcn: Some(10) }], 6000);
        let second = data_segment(2, &[Run { vcn: 2, clusters: 1, lcn: Some(20) }], 6000);
        let merged = attr::merge_segments(&[second, first], 4096).unwrap();
        let data = merged.non_resident.as_ref().unwrap();
        assert_eq!(data.runs.len(), 2);
        assert_eq!(data.runs[0].vcn, 0);
        assert_eq!(data.runs[1].vcn, 2);
        assert_eq!(data.data_size, 6000);
    }

    #[test]
    fn merge_segments_rejects_bad_layouts() {
        let first = data_segment(0, &[Run { vcn: 0, clusters: 1, lcn: Some(10) }], 4096);
        let gap = data_segment(2, &[Run { vcn: 2, clusters: 1, lcn: Some(20) }], 4096);
        assert_eq!(attr::merge_segments(&[first.clone(), gap], 4096).unwrap_err(), FsError::Corrupt);
        let missing_start = data_segment(1, &[Run { vcn: 1, clusters: 1, lcn: Some(20) }], 4096);
        assert_eq!(attr::merge_segments(&[missing_start], 4096).unwrap_err(), FsError::Corrupt);
        let too_large = data_segment(0, &[Run { vcn: 0, clusters: 1, lcn: Some(10) }], 8192);
        assert_eq!(attr::merge_segments(&[too_large], 4096).unwrap_err(), FsError::Corrupt);
        let mut initialized = first;
        initialized.non_resident.as_mut().unwrap().initialized_size = 5000;
        assert_eq!(attr::merge_segments(&[initialized], 4096).unwrap_err(), FsError::Corrupt);
        let resident = record::Attribute {
            kind: 0x80,
            name: Vec::new(),
            resident: Some(vec![1, 2, 3]),
            non_resident: None,
        };
        let merged = attr::merge_segments(&[resident], 4096).unwrap();
        assert_eq!(merged.resident.as_deref(), Some(&[1u8, 2, 3][..]));
        assert!(merged.non_resident.is_none());
    }

    #[test]
    fn merge_segments_rejects_excess_runs() {
        let runs: Vec<Run> = (0..8193)
            .map(|index| Run {
                vcn: index as u64,
                clusters: 1,
                lcn: Some(100 + index as u64),
            })
            .collect();
        let segment = data_segment(0, &runs, 8193 * 4096);
        assert_eq!(
            attr::merge_segments(&[segment], 4096).unwrap_err(),
            FsError::BufferTooSmall
        );
    }

    fn index_root_with_entry() -> Vec<u8> {
        let mut value = vec![0u8; 0x20 + 96 + 16];
        value[0..4].copy_from_slice(&0x30u32.to_le_bytes());
        value[8..12].copy_from_slice(&4096u32.to_le_bytes());
        value[0x10..0x14].copy_from_slice(&0x10u32.to_le_bytes());
        value[0x14..0x18].copy_from_slice(&112u32.to_le_bytes());
        let entry = 0x20usize;
        let reference = (3u64 << 48) | 42;
        value[entry..entry + 8].copy_from_slice(&reference.to_le_bytes());
        value[entry + 8..entry + 10].copy_from_slice(&96u16.to_le_bytes());
        value[entry + 10..entry + 12].copy_from_slice(&76u16.to_le_bytes());
        let key = file_name_bytes("hello", 5, 2048, 0x1000_0000, 1);
        value[entry + 16..entry + 16 + key.len()].copy_from_slice(&key);
        let terminal = entry + 96;
        value[terminal + 8..terminal + 10].copy_from_slice(&16u16.to_le_bytes());
        value[terminal + 12..terminal + 14].copy_from_slice(&0x02u16.to_le_bytes());
        value
    }

    #[test]
    fn index_root_reads_entries() {
        let entries = index::parse_root(&index_root_with_entry()).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].record, 42);
        assert_eq!(entries[0].sequence, 3);
        assert_eq!(entries[0].parent, 5);
        assert_eq!(entries[0].size, 2048);
        assert_eq!(entries[0].namespace, 1);
        assert_eq!(String::from_utf16(&entries[0].name).unwrap(), "hello");
        assert!(entries[0].flags & 0x1000_0000 != 0);
    }

    #[test]
    fn index_root_rejects_short_value() {
        assert_eq!(index::parse_root(&[0u8; 8]).unwrap_err(), FsError::Corrupt);
    }

    #[test]
    fn index_block_restores_fixup_and_parses() {
        let mut block = vec![0u8; 4096];
        block[0..4].copy_from_slice(b"INDX");
        block[4..6].copy_from_slice(&0x28u16.to_le_bytes());
        block[6..8].copy_from_slice(&9u16.to_le_bytes());
        block[0x28..0x2A].copy_from_slice(&0x5A5Au16.to_le_bytes());
        for sector in 1..9 {
            let slot = sector * 512 - 2;
            block[slot..slot + 2].copy_from_slice(&0x5A5Au16.to_le_bytes());
            block[0x28 + sector * 2..0x2A + sector * 2]
                .copy_from_slice(&(sector as u16).to_le_bytes());
        }
        block[0x18..0x1C].copy_from_slice(&0x28u32.to_le_bytes());
        let entry = 0x40usize;
        let reference = (9u64 << 48) | 77;
        block[entry..entry + 8].copy_from_slice(&reference.to_le_bytes());
        let key = file_name_bytes("data.bin", 5, 512, 0x20, 1);
        let entry_len = (16 + key.len() + 7) & !7;
        block[entry + 8..entry + 10].copy_from_slice(&(entry_len as u16).to_le_bytes());
        block[entry + 10..entry + 12].copy_from_slice(&(key.len() as u16).to_le_bytes());
        block[entry + 16..entry + 16 + key.len()].copy_from_slice(&key);
        block[0x1C..0x20].copy_from_slice(&(0x28u32 + entry_len as u32).to_le_bytes());
        let terminal = entry + entry_len;
        block[terminal + 8..terminal + 10].copy_from_slice(&16u16.to_le_bytes());
        block[terminal + 12..terminal + 14].copy_from_slice(&0x02u16.to_le_bytes());
        let mut check = block.clone();
        assert_eq!(record::apply_fixup(&mut check, 512), Ok(()));
        let entries = index::parse_block(&mut block, 512).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].record, 77);
        assert_eq!(entries[0].sequence, 9);
        assert_eq!(String::from_utf16(&entries[0].name).unwrap(), "data.bin");
    }

    #[test]
    fn index_block_rejects_bad_magic() {
        let mut block = vec![0u8; 4096];
        assert_eq!(index::parse_block(&mut block, 512).unwrap_err(), FsError::Corrupt);
    }

    const CLUSTER: usize = 4096;
    const TOTAL_SECTORS: u32 = 4096;
    const MFT_LCN: u64 = 4;
    const MFT_CLUSTERS: u64 = 32;
    const ROOT_RECORD: u64 = 5;
    const DEV_RECORD: u64 = 64;
    const DEV_INDEX_LCN: u64 = 44;

    fn put_u16(buf: &mut [u8], at: usize, value: u16) {
        buf[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(buf: &mut [u8], at: usize, value: u32) {
        buf[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(buf: &mut [u8], at: usize, value: u64) {
        buf[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn apply_usa(record: &mut [u8], sector_size: usize) {
        let count = record.len() / sector_size + 1;
        put_u16(record, 4, 0x30);
        put_u16(record, 6, count as u16);
        put_u16(record, 0x30, 0xAAAA);
        for index in 1..count {
            put_u16(record, 0x30 + index * 2, 0);
            put_u16(record, index * sector_size - 2, 0xAAAA);
        }
    }

    fn resident_attr(kind: u32, value: &[u8]) -> Vec<u8> {
        let len = (24 + value.len() + 7) & !7;
        let mut attr = vec![0u8; len];
        put_u32(&mut attr, 0, kind);
        put_u32(&mut attr, 4, len as u32);
        put_u32(&mut attr, 0x10, value.len() as u32);
        put_u16(&mut attr, 0x14, 24);
        attr[24..24 + value.len()].copy_from_slice(value);
        attr
    }

    fn nonresident_attr_at(
        kind: u32,
        runs: &[u8],
        lowest_vcn: u64,
        highest_vcn: u64,
        data_size: u64,
        initialized_size: u64,
    ) -> Vec<u8> {
        let len = (64 + runs.len() + 7) & !7;
        let mut attr = vec![0u8; len];
        put_u32(&mut attr, 0, kind);
        put_u32(&mut attr, 4, len as u32);
        attr[8] = 1;
        put_u16(&mut attr, 0x0A, 64);
        put_u64(&mut attr, 0x10, lowest_vcn);
        put_u64(&mut attr, 0x18, highest_vcn);
        put_u16(&mut attr, 0x20, 64);
        put_u64(&mut attr, 0x28, data_size);
        put_u64(&mut attr, 0x30, data_size);
        put_u64(&mut attr, 0x38, initialized_size);
        attr[64..64 + runs.len()].copy_from_slice(runs);
        attr
    }

    fn nonresident_attr(
        kind: u32,
        runs: &[u8],
        data_size: u64,
        highest_vcn: u64,
    ) -> Vec<u8> {
        nonresident_attr_at(kind, runs, 0, highest_vcn, data_size, data_size)
    }

    fn file_record_base(
        sequence: u16,
        flags: u16,
        base_ref: u64,
        attrs: &[Vec<u8>],
    ) -> Vec<u8> {
        let mut record = vec![0u8; 1024];
        record[0..4].copy_from_slice(b"FILE");
        put_u16(&mut record, 16, sequence);
        put_u16(&mut record, 18, 1);
        put_u16(&mut record, 20, 0x38);
        put_u16(&mut record, 22, flags);
        put_u64(&mut record, 32, base_ref);
        put_u16(&mut record, 40, 0xFFFF);
        let mut pos = 0x38usize;
        for attr in attrs {
            record[pos..pos + attr.len()].copy_from_slice(attr);
            pos += attr.len();
        }
        put_u32(&mut record, pos, 0xFFFF_FFFF);
        pos += 4;
        put_u32(&mut record, 24, pos as u32);
        put_u32(&mut record, 28, 1024);
        apply_usa(&mut record, 512);
        record
    }

    fn file_record(sequence: u16, flags: u16, attrs: &[Vec<u8>]) -> Vec<u8> {
        file_record_base(sequence, flags, 0, attrs)
    }

    fn index_entry(reference: u64, key: &[u8]) -> Vec<u8> {
        let len = (16 + key.len() + 7) & !7;
        let mut entry = vec![0u8; len];
        put_u64(&mut entry, 0, reference);
        put_u16(&mut entry, 8, len as u16);
        put_u16(&mut entry, 10, key.len() as u16);
        entry[16..16 + key.len()].copy_from_slice(key);
        entry
    }

    fn index_end(subnode: Option<u64>) -> Vec<u8> {
        let len = if subnode.is_some() { 24 } else { 16 };
        let mut entry = vec![0u8; len];
        put_u16(&mut entry, 8, len as u16);
        put_u16(&mut entry, 12, if subnode.is_some() { 0x03 } else { 0x02 });
        if let Some(vcn) = subnode {
            put_u64(&mut entry, 16, vcn);
        }
        entry
    }

    fn index_root_value(entries: &[Vec<u8>]) -> Vec<u8> {
        let entries_len: usize = entries.iter().map(Vec::len).sum();
        let mut value = vec![0u8; 0x20 + entries_len];
        put_u32(&mut value, 0, 0x30);
        put_u32(&mut value, 4, 1);
        put_u32(&mut value, 8, CLUSTER as u32);
        put_u32(&mut value, 12, 1);
        put_u32(&mut value, 0x10, 0x10);
        put_u32(&mut value, 0x14, (0x10 + entries_len) as u32);
        let mut pos = 0x20;
        for entry in entries {
            value[pos..pos + entry.len()].copy_from_slice(entry);
            pos += entry.len();
        }
        value
    }

    fn index_block(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut block = vec![0u8; CLUSTER];
        block[0..4].copy_from_slice(b"INDX");
        put_u16(&mut block, 4, 0x28);
        put_u16(&mut block, 6, 9);
        put_u64(&mut block, 0x10, 0);
        let entries_len: usize = entries.iter().map(Vec::len).sum();
        put_u32(&mut block, 0x18, 0x28);
        put_u32(&mut block, 0x1C, (0x28 + entries_len) as u32);
        put_u32(&mut block, 0x20, CLUSTER as u32);
        let mut pos = 0x40;
        for entry in entries {
            block[pos..pos + entry.len()].copy_from_slice(entry);
            pos += entry.len();
        }
        put_u16(&mut block, 0x28, 0x5A5A);
        for index in 1..9 {
            put_u16(&mut block, 0x28 + index * 2, 0);
            put_u16(&mut block, index * 512 - 2, 0x5A5A);
        }
        block
    }

    fn ntfs_image() -> MemDisk {
        let mut disk = MemDisk::new(TOTAL_SECTORS);
        disk.put(0, &boot_sector());
        let mft = MFT_LCN as usize * CLUSTER;
        let mft_bytes = MFT_CLUSTERS * CLUSTER as u64;
        let runs = [0x11, MFT_CLUSTERS as u8, MFT_LCN as u8, 0x00];
        let data = nonresident_attr(0x80, &runs, mft_bytes, MFT_CLUSTERS - 1);
        disk.put(mft, &file_record(1, 0x0001, &[data]));

        let dev_key = file_name_bytes("Dev", ROOT_RECORD, 0, 0x1000_0000, 1);
        let readme_key = file_name_bytes("readme.txt", ROOT_RECORD, 42, 0x20, 1);
        let root_value = index_root_value(&[
            index_entry((2u64 << 48) | DEV_RECORD, &dev_key),
            index_entry((3u64 << 48) | 65, &readme_key),
            index_end(None),
        ]);
        let root = file_record(1, 0x0003, &[resident_attr(0x90, &root_value)]);
        disk.put(mft + ROOT_RECORD as usize * 1024, &root);

        let cargo_key = file_name_bytes("Cargo.toml", DEV_RECORD, 120, 0x20, 1);
        let dev_value = index_root_value(&[
            index_entry((5u64 << 48) | 67, &cargo_key),
            index_end(Some(0)),
        ]);
        let dev_runs = [0x11, 0x01, DEV_INDEX_LCN as u8, 0x00];
        let allocation =
            nonresident_attr(0xA0, &dev_runs, CLUSTER as u64, 0);
        let dev = file_record(2, 0x0003, &[resident_attr(0x90, &dev_value), allocation]);
        disk.put(mft + DEV_RECORD as usize * 1024, &dev);

        let src_key = file_name_bytes("src", DEV_RECORD, 0, 0x1000_0000, 1);
        let notes_key = file_name_bytes("notes.txt", DEV_RECORD, 200, 0x20, 1);
        let big_key = file_name_bytes("big.bin", DEV_RECORD, 5000, 0x20, 1);
        let block = index_block(&[
            index_entry((4u64 << 48) | 66, &src_key),
            index_entry((6u64 << 48) | 68, &notes_key),
            index_entry((7u64 << 48) | 70, &big_key),
            index_end(None),
        ]);
        disk.put(DEV_INDEX_LCN as usize * CLUSTER, &block);

        for (number, sequence, flags) in [
            (65u64, 3u16, 0x0001u16),
            (66, 4, 0x0003),
            (67, 5, 0x0001),
            (68, 6, 0x0001),
        ] {
            disk.put(mft + number as usize * 1024, &file_record(sequence, flags, &[]));
        }

        let mut data = vec![0u8; 5000];
        for (index, byte) in data.iter_mut().enumerate() {
            *byte = (index % 251) as u8;
        }
        disk.put(100 * CLUSTER, &data[..CLUSTER]);
        disk.put(110 * CLUSTER, &data[CLUSTER..]);
        let list = [list_entry(0x80, 0, 71, 1), list_entry(0x80, 1, 72, 2)].concat();
        let base = file_record_base(
            7,
            0x0001,
            0,
            &[resident_attr(0x20, &list)],
        );
        disk.put(mft + 70 * 1024, &base);
        let base_ref = (7u64 << 48) | 70;
        let first = nonresident_attr_at(0x80, &[0x11, 0x01, 100, 0x00], 0, 0, 5000, 5000);
        let second = nonresident_attr_at(0x80, &[0x11, 0x01, 110, 0x00], 1, 1, 5000, 5000);
        disk.put(mft + 71 * 1024, &file_record_base(1, 0x0001, base_ref, &[first]));
        disk.put(mft + 72 * 1024, &file_record_base(2, 0x0001, base_ref, &[second]));
        disk
    }

    fn names(entries: &[crate::kernel::fs::entry::FsEntry]) -> Vec<String> {
        let mut names: Vec<String> = entries.iter().map(|entry| entry.name.clone()).collect();
        names.sort();
        names
    }

    #[test]
    fn reads_nested_directory_with_sequence_node() {
        let disk = ntfs_image();
        let fs = ntfs::Ntfs::open_at(&disk, 0, TOTAL_SECTORS).unwrap();
        let root = fs.read_dir(&disk, fs.root()).unwrap();
        assert_eq!(names(&root), vec!["Dev", "readme.txt"]);

        let dev = root.iter().find(|entry| entry.name == "Dev").unwrap();
        assert!(dev.is_dir);
        assert_eq!(dev.node, (2u64 << 48) | DEV_RECORD);

        let entries = fs.read_dir(&disk, dev.node).unwrap();
        assert_eq!(names(&entries), vec!["Cargo.toml", "big.bin", "notes.txt", "src"]);
        let cargo = entries.iter().find(|entry| entry.name == "Cargo.toml").unwrap();
        assert_eq!(cargo.size, 120);

        let src = fs.lookup(&disk, dev.node, "src").unwrap();
        assert!(src.is_dir);
        assert_eq!(src.node, (4u64 << 48) | 66);
    }

    #[test]
    fn reads_file_data_through_attribute_list() {
        let disk = ntfs_image();
        let fs = ntfs::Ntfs::open_at(&disk, 0, TOTAL_SECTORS).unwrap();
        let dev = fs.lookup(&disk, fs.root(), "Dev").unwrap();
        let big = fs.lookup(&disk, dev.node, "big.bin").unwrap();
        assert_eq!(big.size, 5000);
        let mut reader = fs.open(&disk, &big).unwrap();
        assert_eq!(reader.size(), 5000);
        let mut buffer = vec![0u8; 5000];
        assert_eq!(reader.read(&disk, &mut buffer).unwrap(), 5000);
        for (index, byte) in buffer.iter().enumerate() {
            assert_eq!(*byte, (index % 251) as u8, "byte {index}");
        }
    }

    #[test]
    fn rejects_oversized_attribute_list() {
        let mut disk = ntfs_image();
        let mft = MFT_LCN as usize * CLUSTER;
        let list = nonresident_attr(0x20, &[0x11, 0x01, 100, 0x00], 128 * 1024 + 1, 32);
        disk.put(mft + 70 * 1024, &file_record_base(7, 0x0001, 0, &[list]));
        let fs = ntfs::Ntfs::open_at(&disk, 0, TOTAL_SECTORS).unwrap();
        let dev = fs.lookup(&disk, fs.root(), "Dev").unwrap();
        let big = fs.lookup(&disk, dev.node, "big.bin").unwrap();
        assert!(matches!(
            fs.open(&disk, &big),
            Err(FsError::BufferTooSmall)
        ));
    }

    #[test]
    fn mount_survives_wrapping_upcase_runs() {
        let mut disk = ntfs_image();
        let mut runs = vec![0x08];
        runs.extend_from_slice(&(1u64 << 52).to_le_bytes());
        runs.push(0);
        let upcase = file_record(
            1,
            0x0001,
            &[nonresident_attr(0x80, &runs, CLUSTER as u64, 0)],
        );
        disk.put(MFT_LCN as usize * CLUSTER + 10 * 1024, &upcase);
        let fs = ntfs::Ntfs::open_at(&disk, 0, TOTAL_SECTORS).unwrap();
        let root = fs.read_dir(&disk, fs.root()).unwrap();
        assert_eq!(names(&root), vec!["Dev", "readme.txt"]);
    }
}
