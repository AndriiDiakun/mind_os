#[path = "fat/dir.rs"]
mod dir;
#[path = "fat/fs.rs"]
mod fs;
#[path = "fat/read.rs"]
mod read;
#[path = "fat/table.rs"]
mod table;
#[path = "fat/write.rs"]
mod write;
#[path = "fat/writer.rs"]
mod writer;

use core::cell::Cell;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::partition::{
    gpt_entries, gpt_has_partition, mbr_has_partition, superfloppy_fat,
};
use crate::kernel::fs::{BootVolume, FsError};
use crate::kernel::utils::{bootlog, cmos};

#[derive(Clone, Debug)]
pub struct FatFile {
    pub name: String,
    pub short_name: String,
    pub is_dir: bool,
    pub size: u32,
    pub first_cluster: u32,
}

pub(crate) struct LocatedEntry {
    pub file: FatFile,
    pub lba: u32,
    pub index: usize,
}

#[derive(Clone, Copy)]
pub(crate) struct DirSlot {
    pub lba: u32,
    pub index: usize,
}

pub(crate) const DIR_READAHEAD: u32 = 8;
pub(crate) const MAX_CHAIN_CLUSTERS: usize = 1 << 18;
const MAX_FAT32_CLUSTERS: u32 = 0x0FFF_FFF5;
const MAX_FAT16_CLUSTERS: u32 = 0xFFF5;
const MAX_SECTORS_PER_CLUSTER: u32 = 128;
const MBR_ENTRY_OFFSETS: [usize; 4] = [446, 462, 478, 494];
const MBR_PARTITION_TYPE_GPT: u8 = 0xEE;

#[derive(Clone)]
pub struct FatFs {
    pub part_start_lba: u32,
    pub sectors_per_cluster: u32,
    pub root_cluster: u32,
    pub is_fat32: bool,
    pub data_start_lba: u32,
    pub fat_start_lba: u32,
    pub sectors_per_fat: u32,
    pub num_fats: u32,
    pub root_dir_lba: u32,
    pub root_entries: u32,
    pub cluster_count: u32,
    pub(crate) alloc_hint: Cell<u32>,
}

pub(crate) const FAT32_EOC: u32 = 0x0FFF_FFFF;
pub(crate) const FAT16_EOC: u32 = 0xFFFF;
pub(crate) const FAT32_EOC_MIN: u32 = 0x0FFF_FFF8;
pub(crate) const FAT16_EOC_MIN: u32 = 0xFFF8;
pub(crate) const FAT_ENTRY_FREE: u32 = 0;
pub(crate) const FAT32_VALUE_MASK: u32 = 0x0FFF_FFFF;
pub(crate) const ATTR_ARCHIVE: u8 = 0x20;
pub(crate) const ATTR_DIRECTORY: u8 = 0x10;
pub(crate) const ATTR_LFN: u8 = 0x0F;
pub(crate) const LFN_SEQ_FIRST: u8 = 0x40;
pub(crate) const DIR_FREE_MARK: u8 = 0x00;
pub(crate) const DIR_DELETED_MARK: u8 = 0xE5;
const DIR_DATE_FALLBACK: u16 = (46 << 9) | (1 << 5) | 1;

pub(crate) fn dos_time() -> u16 {
    let secs = cmos::seconds_of_day();
    let hours = (secs / 3600).min(23) as u16;
    let minutes = ((secs / 60) % 60).min(59) as u16;
    let seconds = (secs % 60).min(59) as u16;
    (hours << 11) | (minutes << 5) | (seconds / 2)
}

pub(crate) fn dos_date() -> u16 {
    let Some(now) = cmos::now() else {
        return DIR_DATE_FALLBACK;
    };
    (((now.year - 1980) as u16) << 9) | ((now.month as u16) << 5) | now.day as u16
}

pub fn volume_label_at(drive: &dyn BlockDevice, part_start_lba: u32) -> Option<String> {
    let mut boot = [0u8; 512];
    drive.read_sector(part_start_lba, &mut boot).ok()?;
    let raw = String::from_utf8_lossy(&boot[0x47..0x52]);
    let text = raw.trim_matches(|ch: char| ch == ' ' || ch == '\0');
    if text.is_empty() || text.eq_ignore_ascii_case("NO NAME") {
        None
    } else {
        Some(String::from(text))
    }
}

impl FatFs {
    pub fn open(drive: &dyn BlockDevice) -> Result<Self, FsError> {
        let mut boot_sector = [0u8; 512];
        drive.read_sector(0, &mut boot_sector)?;

        if boot_sector[510] != 0x55 || boot_sector[511] != 0xAA {
            return Err(FsError::BadSignature);
        }

        let candidates = if boot_sector[0] == 0xEB || boot_sector[0] == 0xE9 {
            Vec::from([(0u32, 0u32)])
        } else {
            match Self::partition_candidates(drive, &boot_sector) {
                Ok(found) => found,
                Err(err) => {
                    bootlog::log("FAT: no partition candidates found\n");
                    return Err(err);
                }
            }
        };

        for (start, total) in candidates {
            if let Ok(fs) = Self::open_partition(drive, start, total) {
                bootlog::log(&format!(
                    "FAT: mounted partition at LBA {}, FAT{}\n",
                    fs.part_start_lba,
                    if fs.is_fat32 { 32 } else { 16 }
                ));
                return Ok(fs);
            }
        }
        Err(FsError::NotFat)
    }

    pub fn open_at(
        drive: &dyn BlockDevice,
        part_start_lba: u32,
        part_total: u32,
    ) -> Result<Self, FsError> {
        Self::open_partition(drive, part_start_lba, part_total)
    }

    fn open_partition(
        drive: &dyn BlockDevice,
        part_start_lba: u32,
        mut part_total: u32,
    ) -> Result<Self, FsError> {
        let mut boot_sector = [0u8; 512];
        drive.read_sector(part_start_lba, &mut boot_sector)?;
        if boot_sector[510] != 0x55 || boot_sector[511] != 0xAA {
            bootlog::log(&format!(
                "FAT: partition at LBA {} rejected: bad VBR signature\n",
                part_start_lba
            ));
            return Err(FsError::BadSignature);
        }

        let bytes_per_sector = u16::from_le_bytes([boot_sector[11], boot_sector[12]]);
        if bytes_per_sector != 512 {
            return Err(FsError::SectorSize);
        }

        let sectors_per_cluster = boot_sector[13] as u32;
        if sectors_per_cluster == 0
            || !sectors_per_cluster.is_power_of_two()
            || sectors_per_cluster > MAX_SECTORS_PER_CLUSTER
        {
            return Err(FsError::NotFat);
        }
        let reserved_sectors = u16::from_le_bytes([boot_sector[14], boot_sector[15]]) as u32;
        let num_fats = boot_sector[16] as u32;
        let root_entries = u16::from_le_bytes([boot_sector[17], boot_sector[18]]) as u32;
        if !matches!(num_fats, 1 | 2) {
            return Err(FsError::NotFat);
        }

        let fat16_sectors = u16::from_le_bytes([boot_sector[22], boot_sector[23]]) as u32;
        let is_fat32 = fat16_sectors == 0;

        let sectors_per_fat = if is_fat32 {
            u32::from_le_bytes([
                boot_sector[36],
                boot_sector[37],
                boot_sector[38],
                boot_sector[39],
            ])
        } else {
            fat16_sectors
        };
        if sectors_per_fat == 0 || reserved_sectors == 0 {
            return Err(FsError::NotFat);
        }

        let root_cluster = if is_fat32 {
            u32::from_le_bytes([
                boot_sector[44],
                boot_sector[45],
                boot_sector[46],
                boot_sector[47],
            ])
        } else {
            0
        };

        if part_total == 0 {
            let total16 = u16::from_le_bytes([boot_sector[19], boot_sector[20]]) as u32;
            part_total = if total16 != 0 {
                total16
            } else {
                u32::from_le_bytes([
                    boot_sector[32],
                    boot_sector[33],
                    boot_sector[34],
                    boot_sector[35],
                ])
            };
        }
        if part_total == 0
            || part_start_lba
                .checked_add(part_total)
                .map_or(true, |end| end > drive.sectors())
        {
            return Err(FsError::Corrupt);
        }

        let fat_start_lba = part_start_lba
            .checked_add(reserved_sectors)
            .ok_or(FsError::Corrupt)?;
        let fat_sectors = num_fats
            .checked_mul(sectors_per_fat)
            .ok_or(FsError::Corrupt)?;
        let root_dir_lba = fat_start_lba
            .checked_add(fat_sectors)
            .ok_or(FsError::Corrupt)?;
        let root_dir_bytes = root_entries.checked_mul(32).ok_or(FsError::Corrupt)?;
        let root_dir_sectors = root_dir_bytes
            .checked_add(511)
            .ok_or(FsError::Corrupt)?
            / 512;
        let data_start_lba = root_dir_lba
            .checked_add(root_dir_sectors)
            .ok_or(FsError::Corrupt)?;

        let relative_data_start = data_start_lba
            .checked_sub(part_start_lba)
            .ok_or(FsError::Corrupt)?;
        let data_sectors = part_total
            .checked_sub(relative_data_start)
            .ok_or(FsError::Corrupt)?;
        let cluster_count = data_sectors / sectors_per_cluster;
        if cluster_count < 2 {
            return Err(FsError::NotFat);
        }
        let max_clusters = if is_fat32 {
            MAX_FAT32_CLUSTERS
        } else {
            MAX_FAT16_CLUSTERS
        };
        if cluster_count > max_clusters {
            return Err(FsError::Corrupt);
        }
        let fat_entries = sectors_per_fat as u64
            * if is_fat32 { 128 } else { 256 };
        if cluster_count as u64 + 2 > fat_entries {
            return Err(FsError::Corrupt);
        }
        if is_fat32 && (root_cluster < 2 || root_cluster >= cluster_count + 2) {
            return Err(FsError::Corrupt);
        }

        Ok(Self {
            part_start_lba,
            sectors_per_cluster,
            root_cluster,
            is_fat32,
            data_start_lba,
            fat_start_lba,
            sectors_per_fat,
            num_fats,
            root_dir_lba,
            root_entries,
            cluster_count,
            alloc_hint: Cell::new(2),
        })
    }

    fn partition_candidates(
        drive: &dyn BlockDevice,
        mbr: &[u8; 512],
    ) -> Result<Vec<(u32, u32)>, FsError> {
        let mut gpt_protective = false;
        let mut entries = Vec::new();
        let mut kinds = [0u8; 4];
        let mut starts = [0u32; 4];
        for (slot, &offset) in MBR_ENTRY_OFFSETS.iter().enumerate() {
            let kind = mbr[offset + 4];
            let lba = u32::from_le_bytes([mbr[offset + 8], mbr[offset + 9], mbr[offset + 10], mbr[offset + 11]]);
            let sectors = u32::from_le_bytes([mbr[offset + 12], mbr[offset + 13], mbr[offset + 14], mbr[offset + 15]]);
            kinds[slot] = kind;
            starts[slot] = lba;
            if kind == MBR_PARTITION_TYPE_GPT {
                gpt_protective = true;
            } else if kind != 0
                && lba != 0
                && sectors != 0
                && lba
                    .checked_add(sectors)
                    .is_some_and(|end| end <= drive.sectors())
            {
                entries.push((lba, sectors));
            }
        }
        bootlog::log(&format!(
            "FAT: MBR kinds {:02X} {:02X} {:02X} {:02X}, starts {} {} {} {}\n",
            kinds[0], kinds[1], kinds[2], kinds[3],
            starts[0], starts[1], starts[2], starts[3]
        ));
        if gpt_protective {
            Self::gpt_candidates(drive)
        } else if entries.is_empty() {
            Err(FsError::NotFat)
        } else {
            Ok(entries)
        }
    }

    fn gpt_candidates(drive: &dyn BlockDevice) -> Result<Vec<(u32, u32)>, FsError> {
        let found = gpt_entries(drive)?;
        bootlog::log(&format!(
            "FAT: GPT: {} partition candidate(s), first at LBA {}\n",
            found.len(),
            found[0].start
        ));
        Ok(found
            .into_iter()
            .take(crate::kernel::fs::partition::GPT_CANDIDATE_LIMIT)
            .map(|entry| (entry.start, entry.sectors))
            .collect())
    }

    pub fn volume_matches(drive: &dyn BlockDevice, volume: &BootVolume) -> bool {
        if volume.start_lba == 0 {
            if volume.sectors != 0 && drive.sectors() != volume.sectors {
                return false;
            }
            return superfloppy_fat(drive);
        }
        let signature = volume
            .signature
            .iter()
            .any(|byte| *byte != 0)
            .then_some(&volume.signature);
        let signature_matches = match signature {
            Some(signature) => {
                if volume.is_gpt {
                    gpt_has_partition(drive, Some(signature), volume.start_lba)
                } else {
                    mbr_has_partition(drive, Some(signature), volume.start_lba)
                }
            }
            None => {
                gpt_has_partition(drive, None, volume.start_lba)
                    || mbr_has_partition(drive, None, volume.start_lba)
            }
        };
        if !signature_matches {
            return false;
        }
        let mut vbr = [0u8; 512];
        drive.read_sector(volume.start_lba, &mut vbr).is_ok()
            && vbr[510] == 0x55
            && vbr[511] == 0xAA
            && (vbr[0] == 0xEB || vbr[0] == 0xE9)
    }

    pub(crate) fn cluster_limit(&self) -> u32 {
        self.cluster_count + 2
    }

    pub(crate) fn valid_cluster(&self, cluster: u32) -> bool {
        cluster >= 2 && cluster < self.cluster_limit()
    }

    pub fn cluster_to_lba(&self, cluster: u32) -> Result<u32, FsError> {
        if !self.valid_cluster(cluster) {
            return Err(FsError::Corrupt);
        }
        let offset = cluster
            .checked_sub(2)
            .and_then(|value| value.checked_mul(self.sectors_per_cluster))
            .ok_or(FsError::Corrupt)?;
        self.data_start_lba
            .checked_add(offset)
            .ok_or(FsError::Corrupt)
    }

    pub fn next_cluster(&self, drive: &dyn BlockDevice, cluster: u32) -> Result<Option<u32>, FsError> {
        if !self.valid_cluster(cluster) {
            return Err(FsError::Corrupt);
        }
        let mut fat_buf = [0u8; 512];
        if self.is_fat32 {
            let fat_offset = cluster.checked_mul(4).ok_or(FsError::Corrupt)?;
            let fat_sector = self
                .fat_start_lba
                .checked_add(fat_offset / 512)
                .ok_or(FsError::Corrupt)?;
            let ent_offset = (fat_offset % 512) as usize;

            drive.read_sector(fat_sector, &mut fat_buf)?;
            let val = u32::from_le_bytes([
                fat_buf[ent_offset],
                fat_buf[ent_offset + 1],
                fat_buf[ent_offset + 2],
                fat_buf[ent_offset + 3],
            ]) & 0x0FFFFFFF;

            if val >= 0x0FFFFFF8 || val == 0 {
                Ok(None)
            } else if self.valid_cluster(val) {
                Ok(Some(val))
            } else {
                Err(FsError::Corrupt)
            }
        } else {
            let fat_offset = cluster.checked_mul(2).ok_or(FsError::Corrupt)?;
            let fat_sector = self
                .fat_start_lba
                .checked_add(fat_offset / 512)
                .ok_or(FsError::Corrupt)?;
            let ent_offset = (fat_offset % 512) as usize;

            drive.read_sector(fat_sector, &mut fat_buf)?;
            let val = u16::from_le_bytes([fat_buf[ent_offset], fat_buf[ent_offset + 1]]) as u32;

            if val >= 0xFFF8 || val == 0 {
                Ok(None)
            } else if self.valid_cluster(val) {
                Ok(Some(val))
            } else {
                Err(FsError::Corrupt)
            }
        }
    }
}
