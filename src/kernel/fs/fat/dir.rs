use alloc::string::String;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::{name_matches, FsError};
use super::{DirSlot, FatFile, FatFs, LocatedEntry, DIR_FREE_MARK, DIR_READAHEAD};

pub(crate) const LFN_UNIT_OFFSETS: [usize; 13] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
const LFN_MAX_UNITS: usize = 260;
const MAX_DIR_ENTRIES: usize = 4096;
const MAX_DIR_ENTRY_BYTES: usize = 256 * 1024;

pub(crate) struct LfnAssembler {
    units: [u16; LFN_MAX_UNITS],
    remaining: u8,
    checksum: u8,
    active: bool,
    ready: bool,
}

impl LfnAssembler {
    pub(crate) const fn new() -> Self {
        Self {
            units: [0; LFN_MAX_UNITS],
            remaining: 0,
            checksum: 0,
            active: false,
            ready: false,
        }
    }

    fn reset(&mut self) {
        self.active = false;
        self.ready = false;
        self.remaining = 0;
    }

    fn feed(&mut self, entry: &[u8; 32]) {
        let seq_raw = entry[0];
        let seq = seq_raw & 0x3F;
        if seq_raw & 0x40 != 0 {
            if seq == 0 || (seq as usize) * 13 > LFN_MAX_UNITS {
                self.reset();
                return;
            }
            self.remaining = seq;
            self.checksum = entry[13];
            self.active = true;
            self.ready = false;
        }
        if !self.active {
            return;
        }
        if seq == 0 || seq != self.remaining || entry[13] != self.checksum {
            self.reset();
            return;
        }

        let base = (seq as usize - 1) * 13;
        for (j, &off) in LFN_UNIT_OFFSETS.iter().enumerate() {
            if base + j < LFN_MAX_UNITS {
                self.units[base + j] = u16::from_le_bytes([entry[off], entry[off + 1]]);
            }
        }

        self.remaining -= 1;
        if self.remaining == 0 {
            self.ready = true;
        }
    }

    fn take(&mut self, checksum: u8) -> Option<String> {
        if !self.ready || (self.checksum != checksum && self.checksum != 0) {
            self.reset();
            return None;
        }

        let mut name = String::new();
        let mut i = 0;
        while i < LFN_MAX_UNITS {
            let hi = self.units[i];
            if hi == 0x0000 || hi == 0xFFFF {
                break;
            }

            let ch = if (0xD800..0xDC00).contains(&hi) {
                i += 1;
                let lo = self.units.get(i).copied().unwrap_or(0);
                if !(0xDC00..0xE000).contains(&lo) {
                    self.reset();
                    return None;
                }
                let cp = 0x10000 + ((hi as u32 - 0xD800) << 10) + (lo as u32 - 0xDC00);
                char::from_u32(cp)?
            } else {
                char::from_u32(hi as u32)?
            };

            name.push(ch);
            i += 1;
        }

        self.reset();
        Some(name)
    }
}

pub(crate) fn short_name_checksum(short11: &[u8]) -> u8 {
    let mut sum = 0u8;
    for &b in short11 {
        sum = sum.rotate_right(1).wrapping_add(b);
    }
    sum
}

pub(crate) fn short_display_name(entry: &[u8; 32]) -> String {
    let mut name_part = [0u8; 8];
    name_part.copy_from_slice(&entry[0..8]);
    let mut ext_part = [0u8; 3];
    ext_part.copy_from_slice(&entry[8..11]);

    let base = core::str::from_utf8(&name_part).unwrap_or("").trim();
    let ext = core::str::from_utf8(&ext_part).unwrap_or("").trim();

    if base.is_empty() {
        return String::new();
    }

    let nt_flags = entry[12];
    let mut name = String::new();
    for c in base.chars() {
        name.push(if nt_flags & 0x08 != 0 {
            c.to_ascii_lowercase()
        } else {
            c
        });
    }

    if !ext.is_empty() {
        name.push('.');
        for c in ext.chars() {
            name.push(if nt_flags & 0x10 != 0 {
                c.to_ascii_lowercase()
            } else {
                c
            });
        }
    }
    name
}

fn collect_free_slots(buf: &[u8], lba: u32, count: usize, slots: &mut Vec<DirSlot>) -> bool {
    for index in 0..16 {
        let mark = buf[index * 32];
        if mark == DIR_FREE_MARK || mark == super::DIR_DELETED_MARK {
            slots.push(DirSlot { lba, index });
            if slots.len() == count {
                return true;
            }
        } else {
            slots.clear();
        }
    }
    false
}

impl FatFs {
    pub fn list_directory(&self, drive: &dyn BlockDevice, cluster: u32) -> Result<Vec<FatFile>, FsError> {
        Ok(self
            .entries_with_slots(drive, cluster)?
            .into_iter()
            .map(|entry| entry.file)
            .collect())
    }

    pub(crate) fn entries_with_slots(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
    ) -> Result<Vec<LocatedEntry>, FsError> {
        let mut files = Vec::new();
        let mut lfn = LfnAssembler::new();
        let mut buf: Vec<u8> = Vec::new();
        let mut name_bytes = 0usize;

        if !self.is_fat32 && cluster == 0 {
            let root_sectors = (self.root_entries * 32 + 511) / 512;
            let mut s = 0;
            while s < root_sectors {
                let run = (root_sectors - s).min(DIR_READAHEAD);
                buf.clear();
                buf.resize(run as usize * 512, 0);
                drive.read_sectors(self.root_dir_lba + s, run, &mut buf)?;
                for (index, chunk) in buf.chunks_exact(512).enumerate() {
                    let lba = self.root_dir_lba + s + index as u32;
                    if !self.parse_sector_entries(chunk, lba, &mut files, &mut lfn, &mut name_bytes) {
                        return Ok(files);
                    }
                }
                s += run;
            }
            return Ok(files);
        }

        let mut cur_cluster = if cluster == 0 { self.root_cluster } else { cluster };
        if !self.valid_cluster(cur_cluster) {
            return Err(FsError::Corrupt);
        }
        let mut power = 1u32;
        let mut lam = 0u32;
        let mut tortoise = cur_cluster;

        loop {
            if !self.valid_cluster(cur_cluster) {
                return Err(FsError::Corrupt);
            }
            let base = self.cluster_to_lba(cur_cluster)?;
            let mut s = 0;
            while s < self.sectors_per_cluster {
                let run = (self.sectors_per_cluster - s).min(DIR_READAHEAD);
                buf.clear();
                buf.resize(run as usize * 512, 0);
                drive.read_sectors(base + s, run, &mut buf)?;
                for (index, chunk) in buf.chunks_exact(512).enumerate() {
                    let lba = base + s + index as u32;
                    if !self.parse_sector_entries(chunk, lba, &mut files, &mut lfn, &mut name_bytes) {
                        return Ok(files);
                    }
                }
                s += run;
            }
            if files.len() >= MAX_DIR_ENTRIES {
                return Err(FsError::BufferTooSmall);
            }
            let Some(next) = self.next_cluster(drive, cur_cluster)? else {
                break;
            };
            if !self.valid_cluster(next) {
                return Err(FsError::Corrupt);
            }
            cur_cluster = next;
            lam += 1;
            if cur_cluster == tortoise {
                return Err(FsError::Corrupt);
            }
            if lam == power {
                tortoise = cur_cluster;
                power = power.saturating_mul(2);
                lam = 0;
            }
        }

        Ok(files)
    }

    pub(crate) fn locate_file(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
        name: &str,
    ) -> Result<Option<LocatedEntry>, FsError> {
        Ok(self
            .entries_with_slots(drive, cluster)?
            .into_iter()
            .find(|entry| {
                !entry.file.is_dir
                    && (name_matches(&entry.file.name, name)
                        || name_matches(&entry.file.short_name, name))
            }))
    }

    pub(crate) fn find_free_dir_slots(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
        count: usize,
    ) -> Result<Option<Vec<DirSlot>>, FsError> {
        let mut slots: Vec<DirSlot> = Vec::with_capacity(count);
        if !self.is_fat32 && cluster == 0 {
            let root_sectors = (self.root_entries * 32 + 511) / 512;
            for s in 0..root_sectors {
                let lba = self.root_dir_lba + s;
                let mut buf = [0u8; 512];
                drive.read_sector(lba, &mut buf)?;
                if collect_free_slots(&buf, lba, count, &mut slots) {
                    return Ok(Some(slots));
                }
            }
            return Ok(None);
        }

        let mut cur = if cluster == 0 { self.root_cluster } else { cluster };
        if !self.valid_cluster(cur) {
            return Err(FsError::Corrupt);
        }
        let mut power = 1u32;
        let mut lam = 0u32;
        let mut tortoise = cur;
        loop {
            if !self.valid_cluster(cur) {
                return Err(FsError::Corrupt);
            }
            let base = self.cluster_to_lba(cur)?;
            for s in 0..self.sectors_per_cluster {
                let lba = base + s;
                let mut buf = [0u8; 512];
                drive.read_sector(lba, &mut buf)?;
                if collect_free_slots(&buf, lba, count, &mut slots) {
                    return Ok(Some(slots));
                }
            }
            match self.next_cluster(drive, cur)? {
                Some(next) => {
                    if !self.valid_cluster(next) {
                        return Err(FsError::Corrupt);
                    }
                    cur = next;
                    lam += 1;
                    if cur == tortoise {
                        return Err(FsError::Corrupt);
                    }
                    if lam == power {
                        tortoise = cur;
                        power = power.saturating_mul(2);
                        lam = 0;
                    }
                }
                None => {
                    let Some(new) = self.take_free_cluster(drive)? else {
                        return Ok(None);
                    };
                    self.write_fat_entry(drive, cur, new)?;
                    self.write_fat_entry(drive, new, self.eoc())?;
                    let zero = [0u8; 512];
                    let base = self.cluster_to_lba(new)?;
                    for s in 0..self.sectors_per_cluster {
                        drive.write_sector(base + s, &zero)?;
                    }
                    self.alloc_hint.set(new.saturating_add(1));
                    cur = new;
                    power = 1;
                    lam = 0;
                    tortoise = cur;
                }
            }
        }
    }

    pub(crate) fn write_entry_at(
        &self,
        drive: &dyn BlockDevice,
        slot: DirSlot,
        entry: &[u8; 32],
    ) -> Result<(), FsError> {
        let mut buf = [0u8; 512];
        drive.read_sector(slot.lba, &mut buf)?;
        let offset = slot.index * 32;
        buf[offset..offset + 32].copy_from_slice(entry);
        drive.write_sector(slot.lba, &buf)
    }

    fn parse_sector_entries(
        &self,
        buf: &[u8],
        lba: u32,
        files: &mut Vec<LocatedEntry>,
        lfn: &mut LfnAssembler,
        name_bytes: &mut usize,
    ) -> bool {
        for i in 0..16 {
            if files.len() >= MAX_DIR_ENTRIES {
                return false;
            }
            let offset = i * 32;
            let mut entry = [0u8; 32];
            entry.copy_from_slice(&buf[offset..offset + 32]);

            if entry[0] == 0x00 {
                return false;
            }
            if entry[0] == 0xE5 {
                lfn.reset();
                continue;
            }
            let first = if entry[0] == 0x05 { 0xE5 } else { entry[0] };

            let attr = entry[11];
            if (attr & 0x0F) == 0x0F {
                lfn.feed(&entry);
                continue;
            }
            if (attr & 0x08) != 0 {
                lfn.reset();
                continue;
            }

            let short_name = short_display_name(&entry);
            if first == 0xE5 || short_name.is_empty() || short_name == "." || short_name == ".." {
                lfn.reset();
                continue;
            }

            let name = lfn
                .take(short_name_checksum(&entry[0..11]))
                .unwrap_or(short_name.clone());

            let cluster_high = u16::from_le_bytes([entry[20], entry[21]]) as u32;
            let cluster_low = u16::from_le_bytes([entry[26], entry[27]]) as u32;
            let first_cluster = (cluster_high << 16) | cluster_low;
            let size = u32::from_le_bytes([entry[28], entry[29], entry[30], entry[31]]);
            let is_dir = (attr & 0x10) != 0;
            if first_cluster == 0 {
                if is_dir || size != 0 {
                    lfn.reset();
                    continue;
                }
            } else if !self.valid_cluster(first_cluster) {
                lfn.reset();
                continue;
            }
            let bytes = name.len().saturating_add(short_name.len());
            if name_bytes.saturating_add(bytes) > MAX_DIR_ENTRY_BYTES {
                return false;
            }
            *name_bytes += bytes;

            files.push(LocatedEntry {
                file: FatFile {
                    name,
                    short_name,
                    is_dir,
                    size,
                    first_cluster,
                },
                lba,
                index: i,
            });
        }
        true
    }
}
