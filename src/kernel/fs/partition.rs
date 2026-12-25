use alloc::format;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::detect::{probe, FsKind};
use crate::kernel::fs::FsError;
use crate::kernel::utils::bootlog;

const MBR_ENTRY_OFFSETS: [usize; 4] = [446, 462, 478, 494];
const MBR_PARTITION_TYPE_GPT: u8 = 0xEE;
const GPT_SIGNATURE: &[u8; 8] = b"EFI PART";
const GPT_ENTRY_ARRAY_LBA: usize = 72;
const GPT_ENTRY_COUNT: usize = 80;
const GPT_ENTRY_SIZE: usize = 84;
const GPT_MAX_ENTRIES: usize = 128;
const GPT_MAX_CANDIDATES: usize = 8;
const ESP_TYPE_GUID: [u8; 16] = [
    0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B,
];
const BASIC_DATA_TYPE_GUID: [u8; 16] = [
    0xA2, 0x0A, 0xD0, 0xEB, 0xE5, 0xB9, 0x33, 0x44, 0x87, 0xC0, 0x68, 0xB6, 0xB7, 0x26, 0x99, 0xC7,
];
const RECOVERY_TYPE_GUID: [u8; 16] = [
    0xA4, 0xBB, 0x94, 0xDE, 0xD1, 0x06, 0x40, 0x4D, 0xA1, 0x6A, 0xBF, 0xD5, 0x01, 0x79, 0xD6, 0xAC,
];
const MSR_TYPE_GUID: [u8; 16] = [
    0x16, 0xE3, 0xC9, 0xE3, 0x5C, 0x0B, 0xB8, 0x4D, 0x81, 0x7D, 0xF9, 0x2D, 0xF0, 0x02, 0x15, 0xAE,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PartitionKind {
    Esp,
    BasicData,
    Recovery,
    Msr,
    Fat,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PartitionInfo {
    pub start_lba: u32,
    pub sectors: u32,
    pub kind: PartitionKind,
    pub fs: FsKind,
    pub is_gpt: bool,
    pub number: u32,
    pub signature: [u8; 16],
}

impl PartitionInfo {
    pub fn is_fat(self) -> bool {
        self.fs == FsKind::Fat
    }

    pub fn size_mb(self) -> u32 {
        self.sectors / 2048
    }

    pub fn is_readable(self) -> bool {
        self.fs.is_readable()
    }

    pub fn is_system(self) -> bool {
        matches!(
            self.kind,
            PartitionKind::Esp | PartitionKind::Recovery | PartitionKind::Msr
        )
    }
}

pub fn choose_default(parts: &[PartitionInfo]) -> Option<PartitionInfo> {
    parts
        .iter()
        .filter(|part| part.is_readable() && !part.is_system())
        .min_by_key(|part| default_rank(part.fs, part.kind))
        .copied()
}

fn default_rank(fs: FsKind, kind: PartitionKind) -> u8 {
    match (fs, kind) {
        (FsKind::Ntfs | FsKind::ExFat, PartitionKind::BasicData) => 0,
        (FsKind::Fat, PartitionKind::BasicData | PartitionKind::Fat) => 1,
        (FsKind::Ntfs | FsKind::ExFat, _) => 2,
        (FsKind::Fat, _) => 3,
        _ => 4,
    }
}

pub(crate) struct GptEntry {
    pub start: u32,
    pub sectors: u32,
    pub kind: PartitionKind,
    pub number: u32,
    pub unique: [u8; 16],
}

pub(crate) fn le_u64(bytes: &[u8]) -> u64 {
    let mut raw = [0u8; 8];
    raw.copy_from_slice(&bytes[..8]);
    u64::from_le_bytes(raw)
}

pub fn scan_partitions(drive: &dyn BlockDevice) -> Vec<PartitionInfo> {
    let mut out: Vec<PartitionInfo> = Vec::new();
    let mut mbr = [0u8; 512];
    if drive.read_sector(0, &mut mbr).is_err() || mbr[510] != 0x55 || mbr[511] != 0xAA {
        return out;
    }
    if mbr[0] == 0xEB || mbr[0] == 0xE9 {
        let fs = probe(drive, 0);
        if fs != FsKind::Unknown {
            out.push(PartitionInfo {
                start_lba: 0,
                sectors: drive.sectors(),
                kind: if fs == FsKind::Fat {
                    PartitionKind::Fat
                } else {
                    PartitionKind::BasicData
                },
                fs,
                is_gpt: false,
                number: 0,
                signature: [0u8; 16],
            });
        }
        return out;
    }

    let disk_signature = [mbr[440], mbr[441], mbr[442], mbr[443]];
    let mut gpt_protective = false;
    let mut mbr_parts: Vec<PartitionInfo> = Vec::new();
    for (slot, &offset) in MBR_ENTRY_OFFSETS.iter().enumerate() {
        let kind = mbr[offset + 4];
        let lba = u32::from_le_bytes([
            mbr[offset + 8],
            mbr[offset + 9],
            mbr[offset + 10],
            mbr[offset + 11],
        ]);
        let sectors = u32::from_le_bytes([
            mbr[offset + 12],
            mbr[offset + 13],
            mbr[offset + 14],
            mbr[offset + 15],
        ]);
        if kind == MBR_PARTITION_TYPE_GPT {
            gpt_protective = true;
        } else if kind != 0
            && lba != 0
            && sectors != 0
            && lba
                .checked_add(sectors)
                .is_some_and(|end| end <= drive.sectors())
        {
            let part_kind = match kind {
                0x01 | 0x04 | 0x06 | 0x0B | 0x0C | 0x0E | 0xEF => PartitionKind::Fat,
                0x07 => PartitionKind::BasicData,
                0x27 => PartitionKind::Recovery,
                _ => PartitionKind::Other,
            };
            let mut signature = [0u8; 16];
            signature[..4].copy_from_slice(&disk_signature);
            mbr_parts.push(PartitionInfo {
                start_lba: lba,
                sectors,
                kind: part_kind,
                fs: FsKind::Unknown,
                is_gpt: false,
                number: (slot + 1) as u32,
                signature,
            });
        }
    }

    if gpt_protective {
        match gpt_entries(drive) {
            Ok(entries) => {
                for entry in entries {
                    out.push(PartitionInfo {
                        start_lba: entry.start,
                        sectors: entry.sectors,
                        kind: entry.kind,
                        fs: FsKind::Unknown,
                        is_gpt: true,
                        number: entry.number,
                        signature: entry.unique,
                    });
                }
            }
            Err(_) => out = mbr_parts,
        }
    } else {
        out = mbr_parts;
    }
    for part in out.iter_mut() {
        part.fs = probe(drive, part.start_lba);
    }
    out.sort_by_key(|p| p.start_lba);
    out
}

pub(crate) fn gpt_entries(drive: &dyn BlockDevice) -> Result<Vec<GptEntry>, FsError> {
    let mut found: Vec<(u8, GptEntry)> = Vec::new();
    let mut entry0_guid = [0u8; 16];
    let mut entry0_first = 0u64;
    let mut entry0_last = 0u64;
    gpt_visit_entries(drive, |index, entry| {
        if index == 0 {
            entry0_guid.copy_from_slice(&entry[0..16]);
            entry0_first = le_u64(&entry[32..40]);
            entry0_last = le_u64(&entry[40..48]);
        }
        let type_guid = &entry[0..16];
        if type_guid.iter().all(|b| *b == 0) {
            return;
        }
        let first = le_u64(&entry[32..40]);
        let last = le_u64(&entry[40..48]);
        if first == 0
            || last < first
            || last >= drive.sectors() as u64
            || last > u32::MAX as u64
            || last - first >= u32::MAX as u64
        {
            return;
        }
        let (priority, kind) = if *type_guid == ESP_TYPE_GUID {
            (0, PartitionKind::Esp)
        } else if *type_guid == BASIC_DATA_TYPE_GUID {
            (1, PartitionKind::BasicData)
        } else if *type_guid == RECOVERY_TYPE_GUID {
            (2, PartitionKind::Recovery)
        } else if *type_guid == MSR_TYPE_GUID {
            (3, PartitionKind::Msr)
        } else {
            (4, PartitionKind::Other)
        };
        let mut unique = [0u8; 16];
        unique.copy_from_slice(&entry[16..32]);
        found.push((
            priority,
            GptEntry {
                start: first as u32,
                sectors: (last - first + 1) as u32,
                kind,
                number: (index + 1) as u32,
                unique,
            },
        ));
    })?;
    if found.is_empty() {
        bootlog::log(&format!(
            "PART: GPT header valid but no entries: entry0 guid {:02X}{:02X}{:02X}{:02X}-{:02X}{:02X} first {} last {}\n",
            entry0_guid[0], entry0_guid[1], entry0_guid[2], entry0_guid[3],
            entry0_guid[4], entry0_guid[5],
            entry0_first, entry0_last
        ));
        return Err(FsError::NotFat);
    }
    found.sort_by_key(|(priority, entry)| (*priority, entry.number));
    Ok(found.into_iter().map(|(_, entry)| entry).collect())
}

fn gpt_visit_entries<F>(drive: &dyn BlockDevice, mut visit: F) -> Result<(), FsError>
where
    F: FnMut(usize, &[u8]),
{
    let mut header = [0u8; 512];
    if let Err(err) = drive.read_sector(1, &mut header) {
        bootlog::log(&format!("PART: GPT: LBA1 read failed: {:?}\n", err));
        return Err(err);
    }
    if header[0..8] != *GPT_SIGNATURE {
        bootlog::log(&format!(
            "PART: GPT protective MBR but LBA1 sig {:02X} {:02X} {:02X} {:02X} {:02X} {:02X} {:02X} {:02X} (want EFI PART)\n",
            header[0], header[1], header[2], header[3], header[4], header[5], header[6], header[7]
        ));
        return Err(FsError::NotFat);
    }
    let count_raw = u32::from_le_bytes([
        header[GPT_ENTRY_COUNT],
        header[GPT_ENTRY_COUNT + 1],
        header[GPT_ENTRY_COUNT + 2],
        header[GPT_ENTRY_COUNT + 3],
    ]) as usize;
    let count = count_raw.min(GPT_MAX_ENTRIES);
    let entry_size = u32::from_le_bytes([
        header[GPT_ENTRY_SIZE],
        header[GPT_ENTRY_SIZE + 1],
        header[GPT_ENTRY_SIZE + 2],
        header[GPT_ENTRY_SIZE + 3],
    ]) as usize;
    let array_lba = u32::from_le_bytes([
        header[GPT_ENTRY_ARRAY_LBA],
        header[GPT_ENTRY_ARRAY_LBA + 1],
        header[GPT_ENTRY_ARRAY_LBA + 2],
        header[GPT_ENTRY_ARRAY_LBA + 3],
    ]);
    if count == 0 || entry_size < 72 || entry_size > 512 || array_lba == 0 {
        bootlog::log(&format!(
            "PART: GPT: header rejected: entries {} size {} array_lba {}\n",
            count_raw, entry_size, array_lba
        ));
        return Err(FsError::NotFat);
    }
    let array_bytes = count
        .checked_mul(entry_size)
        .ok_or(FsError::Corrupt)?;
    let array_sectors = array_bytes.div_ceil(512) as u32;
    if array_lba
        .checked_add(array_sectors)
        .map_or(true, |end| end > drive.sectors())
    {
        return Err(FsError::NotFat);
    }

    let mut sector_buf = [0u8; 512];
    let mut sector_cache: u32 = u32::MAX;
    for index in 0..count {
        let byte_offset = index * entry_size;
        let within = byte_offset % 512;
        if within + entry_size > 512 {
            continue;
        }
        let sector = array_lba
            .checked_add((byte_offset / 512) as u32)
            .ok_or(FsError::Corrupt)?;
        if sector != sector_cache {
            if let Err(err) = drive.read_sector(sector, &mut sector_buf) {
                bootlog::log(&format!(
                    "PART: GPT: entry array read failed at LBA {}: {:?}\n",
                    sector, err
                ));
                return Err(err);
            }
            sector_cache = sector;
        }
        visit(index, &sector_buf[within..within + entry_size]);
    }
    Ok(())
}

pub(crate) fn mbr_has_partition(
    drive: &dyn BlockDevice,
    signature: Option<&[u8; 16]>,
    start_lba: u32,
) -> bool {
    let mut mbr = [0u8; 512];
    if drive.read_sector(0, &mut mbr).is_err() || mbr[510] != 0x55 || mbr[511] != 0xAA {
        return false;
    }
    if let Some(signature) = signature {
        if mbr[440..444] != signature[..4] {
            return false;
        }
    }
    MBR_ENTRY_OFFSETS.iter().any(|&offset| {
        u32::from_le_bytes([
            mbr[offset + 8],
            mbr[offset + 9],
            mbr[offset + 10],
            mbr[offset + 11],
        ]) == start_lba
    })
}

pub(crate) fn gpt_has_partition(
    drive: &dyn BlockDevice,
    signature: Option<&[u8; 16]>,
    start_lba: u32,
) -> bool {
    let mut header = [0u8; 512];
    if drive.read_sector(1, &mut header).is_err() || header[0..8] != *GPT_SIGNATURE {
        return false;
    }
    let mut matched = false;
    let _ = gpt_visit_entries(drive, |_, entry| {
        if matched || le_u64(&entry[32..40]) != start_lba as u64 {
            return;
        }
        if let Some(signature) = signature {
            let unique_guid = &entry[16..32];
            let type_guid = &entry[0..16];
            if unique_guid != signature && type_guid != signature {
                return;
            }
        }
        matched = true;
    });
    matched
}

pub(crate) fn superfloppy_fat(drive: &dyn BlockDevice) -> bool {
    let mut vbr = [0u8; 512];
    if drive.read_sector(0, &mut vbr).is_err() || vbr[510] != 0x55 || vbr[511] != 0xAA {
        return false;
    }
    if vbr[0] != 0xEB && vbr[0] != 0xE9 {
        return false;
    }
    let bytes_per_sector = u16::from_le_bytes([vbr[11], vbr[12]]);
    let reserved_sectors = u16::from_le_bytes([vbr[14], vbr[15]]);
    bytes_per_sector == 512
        && vbr[13].is_power_of_two()
        && reserved_sectors != 0
        && matches!(vbr[16], 1 | 2)
}

pub(crate) const GPT_CANDIDATE_LIMIT: usize = GPT_MAX_CANDIDATES;
