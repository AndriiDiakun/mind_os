use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::{eq_ignore_case, FsError};
use super::dir::{short_display_name, short_name_checksum, LFN_UNIT_OFFSETS};
use super::{
    dos_date, dos_time, DirSlot, FatFs, LocatedEntry, ATTR_DIRECTORY, ATTR_LFN,
    LFN_SEQ_FIRST, MAX_CHAIN_CLUSTERS,
};

fn assemble_short(base: &str, ext: &str) -> [u8; 11] {
    let mut short = [b' '; 11];
    for (i, byte) in base.bytes().take(8).enumerate() {
        short[i] = byte;
    }
    for (i, byte) in ext.bytes().take(3).enumerate() {
        short[8 + i] = byte;
    }
    short
}

impl FatFs {
    pub fn write_file(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
        name: &str,
        data: &[u8],
    ) -> Result<(), FsError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(FsError::NotFound);
        }
        if data.len() > u32::MAX as usize {
            return Err(FsError::NoSpace);
        }
        let cluster_bytes = self.sectors_per_cluster as usize * 512;
        if cluster_bytes == 0 {
            return Err(FsError::Corrupt);
        }
        let existing = self.locate_file(drive, cluster, name)?;
        let old_first = existing.as_ref().map(|e| e.file.first_cluster).unwrap_or(0);
        if old_first != 0 && !self.valid_cluster(old_first) {
            return Err(FsError::Corrupt);
        }

        let needed = data.len().div_ceil(cluster_bytes);
        if needed > MAX_CHAIN_CLUSTERS {
            return Err(FsError::NoSpace);
        }
        let mut chain = if old_first >= 2 && needed > 0 {
            self.cluster_chain(drive, old_first, needed.saturating_add(1))?
        } else {
            Vec::new()
        };
        if chain.len() < needed {
            let extra = needed - chain.len();
            let Some(more) = self.allocate_chain(drive, extra)? else {
                return Err(FsError::NoSpace);
            };
            if let Some(&last) = chain.last() {
                self.write_fat_entry(drive, last, more[0])?;
            }
            chain.extend_from_slice(&more);
        }

        for (index, &file_cluster) in chain.iter().take(needed).enumerate() {
            let base_lba = self.cluster_to_lba(file_cluster)?;
            let cluster_offset = index * cluster_bytes;
            let mut sector = 0usize;
            while sector < self.sectors_per_cluster as usize {
                let lba = base_lba
                    .checked_add(sector as u32)
                    .ok_or(FsError::Corrupt)?;
                let offset = cluster_offset + sector * 512;
                if offset >= data.len() {
                    drive.write_sector(lba, &[0u8; 512])?;
                    sector += 1;
                    continue;
                }
                let available = data.len() - offset;
                let run = (available / 512).min(self.sectors_per_cluster as usize - sector);
                if run > 1 {
                    drive.write_sectors(
                        lba,
                        run as u32,
                        &data[offset..offset + run * 512],
                    )?;
                    sector += run;
                } else {
                    let mut buf = [0u8; 512];
                    let take = available.min(512);
                    buf[..take].copy_from_slice(&data[offset..offset + take]);
                    drive.write_sector(lba, &buf)?;
                    sector += 1;
                }
            }
        }

        let new_first = chain.first().copied().unwrap_or(0);
        match existing {
            Some(located) => {
                self.update_dir_entry(drive, &located, new_first, data.len() as u32)?
            }
            None => self.create_entry(
                drive,
                cluster,
                name,
                super::ATTR_ARCHIVE,
                new_first,
                data.len() as u32,
            )?,
        }

        if needed == 0 {
            if old_first >= 2 {
                self.free_chain(drive, old_first)?;
            }
        } else if chain.len() > needed {
            self.write_fat_entry(drive, chain[needed - 1], self.eoc())?;
            self.free_chain(drive, chain[needed])?;
        }
        drive.sync();
        Ok(())
    }

    pub(crate) fn write_dot_entries(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
        parent: u32,
    ) -> Result<(), FsError> {
        let mut buf = [0u8; 512];
        self.fill_dir_entry(&mut buf[0..32], b".          ", cluster);
        self.fill_dir_entry(&mut buf[32..64], b"..         ", parent);
        drive.write_sector(self.cluster_to_lba(cluster)?, &buf)
    }

    fn fill_dir_entry(&self, entry: &mut [u8], name: &[u8; 11], cluster: u32) {
        entry[0..11].copy_from_slice(name);
        entry[11] = ATTR_DIRECTORY;
        let time = dos_time();
        let date = dos_date();
        entry[14..16].copy_from_slice(&time.to_le_bytes());
        entry[16..18].copy_from_slice(&date.to_le_bytes());
        entry[18..20].copy_from_slice(&date.to_le_bytes());
        entry[22..24].copy_from_slice(&time.to_le_bytes());
        entry[24..26].copy_from_slice(&date.to_le_bytes());
        entry[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
        entry[26..28].copy_from_slice(&((cluster & 0xFFFF) as u16).to_le_bytes());
    }

    pub(crate) fn update_dir_entry(
        &self,
        drive: &dyn BlockDevice,
        located: &LocatedEntry,
        first_cluster: u32,
        size: u32,
    ) -> Result<(), FsError> {
        let mut buf = [0u8; 512];
        drive.read_sector(located.lba, &mut buf)?;
        let offset = located.index * 32;
        buf[offset + 20..offset + 22]
            .copy_from_slice(&((first_cluster >> 16) as u16).to_le_bytes());
        buf[offset + 22..offset + 24].copy_from_slice(&dos_time().to_le_bytes());
        buf[offset + 24..offset + 26].copy_from_slice(&dos_date().to_le_bytes());
        buf[offset + 26..offset + 28].copy_from_slice(&((first_cluster & 0xFFFF) as u16).to_le_bytes());
        buf[offset + 28..offset + 32].copy_from_slice(&size.to_le_bytes());
        drive.write_sector(located.lba, &buf)
    }

    pub(crate) fn create_entry(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
        name: &str,
        attr: u8,
        first_cluster: u32,
        size: u32,
    ) -> Result<(), FsError> {
        let short = self.make_short_name(drive, cluster, name)?;
        let mut entry = [0u8; 32];
        entry[0..11].copy_from_slice(&short);
        entry[11] = attr;
        let time = dos_time();
        let date = dos_date();
        entry[14..16].copy_from_slice(&time.to_le_bytes());
        entry[16..18].copy_from_slice(&date.to_le_bytes());
        entry[18..20].copy_from_slice(&date.to_le_bytes());
        entry[22..24].copy_from_slice(&time.to_le_bytes());
        entry[24..26].copy_from_slice(&date.to_le_bytes());
        entry[20..22].copy_from_slice(&((first_cluster >> 16) as u16).to_le_bytes());
        entry[26..28].copy_from_slice(&((first_cluster & 0xFFFF) as u16).to_le_bytes());
        entry[28..32].copy_from_slice(&size.to_le_bytes());

        let checksum = short_name_checksum(&short);
        let units: Vec<u16> = name.encode_utf16().collect();
        if units.len() > 255 {
            return Err(FsError::InvalidName);
        }
        let lfn_count = if short_display_name(&entry) == name {
            0
        } else {
            units.len().div_ceil(13)
        };

        let Some(slots) = self.find_free_dir_slots(drive, cluster, lfn_count + 1)? else {
            return Err(FsError::NoSpace);
        };
        if lfn_count > 0 {
            self.write_lfn_entries(drive, &units, checksum, &slots[..lfn_count])?;
        }
        self.write_entry_at(drive, slots[lfn_count], &entry)
    }

    fn make_short_name(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
        name: &str,
    ) -> Result<[u8; 11], FsError> {
        const VALID_SHORT: &str = "!#$%&'()-@^_`{}~";
        let is_valid = |c: char| c.is_ascii_alphanumeric() || VALID_SHORT.contains(c);

        let (base_raw, ext_raw) = match name.rfind('.') {
            Some(pos) if pos > 0 && pos + 1 < name.len() => (&name[..pos], &name[pos + 1..]),
            _ => (name, ""),
        };
        let sanitize = |part: &str, limit: usize| -> String {
            part.chars()
                .map(|c| if is_valid(c) { c.to_ascii_uppercase() } else { '_' })
                .take(limit)
                .collect()
        };
        let base = sanitize(base_raw, 8);
        let ext = sanitize(ext_raw, 3);
        if base.is_empty() {
            return Err(FsError::NotFound);
        }

        let entries = self.entries_with_slots(drive, cluster)?;
        let taken = |candidate: &str| {
            entries.iter().any(|entry| {
                eq_ignore_case(&entry.file.short_name, candidate)
                    || eq_ignore_case(&entry.file.name, candidate)
            })
        };
        let display = |base: &str, ext: &str| {
            if ext.is_empty() {
                String::from(base)
            } else {
                alloc::format!("{}.{}", base, ext)
            }
        };

        if !taken(&display(&base, &ext)) {
            return Ok(assemble_short(&base, &ext));
        }
        for n in 1..=9u32 {
            let mut tail = String::from(&base[..base.len().min(6)]);
            tail.push('~');
            tail.push_str(&format!("{}", n));
            if !taken(&display(&tail, &ext)) {
                return Ok(assemble_short(&tail, &ext));
            }
        }
        Err(FsError::Exists)
    }

    fn write_lfn_entries(
        &self,
        drive: &dyn BlockDevice,
        units: &[u16],
        checksum: u8,
        slots: &[DirSlot],
    ) -> Result<(), FsError> {
        let count = slots.len();
        for seq in (1..=count).rev() {
            let mut entry = [0u8; 32];
            entry[0] = if seq == count {
                LFN_SEQ_FIRST | seq as u8
            } else {
                seq as u8
            };
            entry[11] = ATTR_LFN;
            entry[13] = checksum;
            for (j, &offset) in LFN_UNIT_OFFSETS.iter().enumerate() {
                let index = (seq - 1) * 13 + j;
                let unit = if index < units.len() {
                    units[index]
                } else if index == units.len() {
                    0x0000
                } else {
                    0xFFFF
                };
                entry[offset..offset + 2].copy_from_slice(&unit.to_le_bytes());
            }
            self.write_entry_at(drive, slots[count - seq], &entry)?;
        }
        Ok(())
    }
}
