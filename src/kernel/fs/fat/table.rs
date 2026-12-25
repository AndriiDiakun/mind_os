use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::FsError;
use super::{
    FatFs, FAT16_EOC, FAT16_EOC_MIN, FAT32_EOC, FAT32_EOC_MIN, FAT32_VALUE_MASK, FAT_ENTRY_FREE,
    MAX_CHAIN_CLUSTERS,
};

const FAT_UPDATE_BATCH: usize = 512;

impl FatFs {
    pub(crate) fn eoc(&self) -> u32 {
        if self.is_fat32 {
            FAT32_EOC
        } else {
            FAT16_EOC
        }
    }

    pub(crate) fn is_eoc(&self, value: u32) -> bool {
        if self.is_fat32 {
            value >= FAT32_EOC_MIN
        } else {
            value >= FAT16_EOC_MIN
        }
    }

    fn fat_entry_loc(&self, cluster: u32) -> Result<(u32, usize), FsError> {
        if cluster >= self.cluster_limit() {
            return Err(FsError::Corrupt);
        }
        let width = if self.is_fat32 { 4u64 } else { 2u64 };
        let offset = cluster as u64 * width;
        let lba = self
            .fat_start_lba
            .checked_add((offset / 512) as u32)
            .ok_or(FsError::Corrupt)?;
        Ok((lba, (offset % 512) as usize))
    }

    pub(crate) fn read_fat_entry_cached(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
        cache: &mut Option<(u32, [u8; 512])>,
    ) -> Result<u32, FsError> {
        let (lba, offset) = self.fat_entry_loc(cluster)?;
        let fresh = cache.as_ref().map_or(true, |(cached, _)| *cached != lba);
        if fresh {
            let mut data = [0u8; 512];
            drive.read_sector(lba, &mut data)?;
            *cache = Some((lba, data));
        }
        let data = &cache.as_ref().ok_or(FsError::ReadError)?.1;
        Ok(if self.is_fat32 {
            u32::from_le_bytes([
                data[offset],
                data[offset + 1],
                data[offset + 2],
                data[offset + 3],
            ]) & FAT32_VALUE_MASK
        } else {
            u16::from_le_bytes([data[offset], data[offset + 1]]) as u32
        })
    }

    pub(crate) fn write_fat_entry(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
        value: u32,
    ) -> Result<(), FsError> {
        let (lba, offset) = self.fat_entry_loc(cluster)?;
        let mut buf = [0u8; 512];
        drive.read_sector(lba, &mut buf)?;
        if self.is_fat32 {
            let old = u32::from_le_bytes([
                buf[offset],
                buf[offset + 1],
                buf[offset + 2],
                buf[offset + 3],
            ]);
            let new = (old & !FAT32_VALUE_MASK) | (value & FAT32_VALUE_MASK);
            buf[offset..offset + 4].copy_from_slice(&new.to_le_bytes());
        } else {
            buf[offset..offset + 2].copy_from_slice(&(value as u16).to_le_bytes());
        }
        for copy in 0..self.num_fats {
            let copy_lba = copy
                .checked_mul(self.sectors_per_fat)
                .and_then(|offset| lba.checked_add(offset))
                .ok_or(FsError::Corrupt)?;
            drive.write_sector(copy_lba, &buf)?;
        }
        Ok(())
    }

    fn find_free_cluster(
        &self,
        drive: &dyn BlockDevice,
        start: u32,
    ) -> Result<Option<u32>, FsError> {
        let mut buf = [0u8; 512];
        let step: u32 = if self.is_fat32 { 128 } else { 256 };
        let limit = 2 + self.cluster_count;
        let first = start.max(2);
        let mut sector_start = first - first % step;
        while sector_start < limit {
            let (lba, _) = self.fat_entry_loc(sector_start)?;
            drive.read_sector(lba, &mut buf)?;
            for i in 0..step {
                let cluster = sector_start + i;
                if cluster < first {
                    continue;
                }
                if cluster >= limit {
                    return Ok(None);
                }
                let raw = if self.is_fat32 {
                    u32::from_le_bytes([
                        buf[i as usize * 4],
                        buf[i as usize * 4 + 1],
                        buf[i as usize * 4 + 2],
                        buf[i as usize * 4 + 3],
                    ]) & FAT32_VALUE_MASK
                } else {
                    u16::from_le_bytes([buf[i as usize * 2], buf[i as usize * 2 + 1]]) as u32
                };
                if raw == FAT_ENTRY_FREE {
                    return Ok(Some(cluster));
                }
            }
            sector_start += step;
        }
        Ok(None)
    }

    pub(crate) fn take_free_cluster(&self, drive: &dyn BlockDevice) -> Result<Option<u32>, FsError> {
        if let Some(cluster) = self.find_free_cluster(drive, self.alloc_hint.get())? {
            return Ok(Some(cluster));
        }
        if self.alloc_hint.get() > 2 {
            return self.find_free_cluster(drive, 2);
        }
        Ok(None)
    }

    fn scan_free_clusters(
        &self,
        drive: &dyn BlockDevice,
        start: u32,
        end: u32,
        target: usize,
        out: &mut Vec<u32>,
    ) -> Result<(), FsError> {
        let step: u32 = if self.is_fat32 { 128 } else { 256 };
        let limit = (2 + self.cluster_count).min(end);
        let first = start.max(2);
        if first >= limit || out.len() >= target {
            return Ok(());
        }
        let mut buf = [0u8; 512];
        let mut sector_start = first - first % step;
        while sector_start < limit && out.len() < target {
            let (lba, _) = self.fat_entry_loc(sector_start)?;
            drive.read_sector(lba, &mut buf)?;
            for i in 0..step {
                let cluster = sector_start + i;
                if cluster < first {
                    continue;
                }
                if cluster >= limit {
                    break;
                }
                let raw = if self.is_fat32 {
                    u32::from_le_bytes([
                        buf[i as usize * 4],
                        buf[i as usize * 4 + 1],
                        buf[i as usize * 4 + 2],
                        buf[i as usize * 4 + 3],
                    ]) & FAT32_VALUE_MASK
                } else {
                    u16::from_le_bytes([buf[i as usize * 2], buf[i as usize * 2 + 1]]) as u32
                };
                if raw == FAT_ENTRY_FREE {
                    out.push(cluster);
                    if out.len() >= target {
                        break;
                    }
                }
            }
            sector_start += step;
        }
        Ok(())
    }

    fn take_free_clusters(
        &self,
        drive: &dyn BlockDevice,
        needed: usize,
    ) -> Result<Vec<u32>, FsError> {
        let mut clusters = Vec::with_capacity(needed);
        let hint = self.alloc_hint.get().max(2);
        let limit = 2 + self.cluster_count;
        self.scan_free_clusters(drive, hint, limit, needed, &mut clusters)?;
        if clusters.len() < needed && hint > 2 {
            self.scan_free_clusters(drive, 2, hint, needed, &mut clusters)?;
        }
        Ok(clusters)
    }

    fn apply_fat_updates(
        &self,
        drive: &dyn BlockDevice,
        updates: &mut [(u32, u32)],
    ) -> Result<(), FsError> {
        if updates.is_empty() {
            return Ok(());
        }
        updates.sort_unstable_by_key(|&(cluster, _)| cluster);
        let mut buf = [0u8; 512];
        let mut index = 0usize;
        while index < updates.len() {
            let lba = self.fat_entry_loc(updates[index].0)?.0;
            drive.read_sector(lba, &mut buf)?;
            while index < updates.len() {
                let (cluster, value) = updates[index];
                let (entry_lba, offset) = self.fat_entry_loc(cluster)?;
                if entry_lba != lba {
                    break;
                }
                if self.is_fat32 {
                    let old = u32::from_le_bytes([
                        buf[offset],
                        buf[offset + 1],
                        buf[offset + 2],
                        buf[offset + 3],
                    ]);
                    let new = (old & !FAT32_VALUE_MASK) | (value & FAT32_VALUE_MASK);
                    buf[offset..offset + 4].copy_from_slice(&new.to_le_bytes());
                } else {
                    buf[offset..offset + 2].copy_from_slice(&(value as u16).to_le_bytes());
                }
                index += 1;
            }
            for copy in 0..self.num_fats {
                let copy_lba = copy
                    .checked_mul(self.sectors_per_fat)
                    .and_then(|offset| lba.checked_add(offset))
                    .ok_or(FsError::Corrupt)?;
                drive.write_sector(copy_lba, &buf)?;
            }
        }
        Ok(())
    }

    pub(crate) fn allocate_chain(
        &self,
        drive: &dyn BlockDevice,
        needed: usize,
    ) -> Result<Option<Vec<u32>>, FsError> {
        if needed > MAX_CHAIN_CLUSTERS {
            return Err(FsError::NoSpace);
        }
        let clusters = self.take_free_clusters(drive, needed)?;
        if clusters.len() < needed {
            return Ok(None);
        }
        let mut updates: Vec<(u32, u32)> = Vec::with_capacity(clusters.len() * 2);
        let mut previous: Option<u32> = None;
        for &cluster in clusters.iter() {
            if let Some(previous) = previous {
                updates.push((previous, cluster));
            }
            updates.push((cluster, self.eoc()));
            previous = Some(cluster);
        }
        self.apply_fat_updates(drive, &mut updates)?;
        if let Some(&last) = clusters.last() {
            self.alloc_hint.set(last + 1);
        }
        Ok(Some(clusters))
    }

    pub(crate) fn free_chain(&self, drive: &dyn BlockDevice, first: u32) -> Result<(), FsError> {
        if first == 0 {
            return Ok(());
        }
        if !self.valid_cluster(first) {
            return Err(FsError::Corrupt);
        }
        let mut cache = None;
        if self.read_fat_entry_cached(drive, first, &mut cache)? == FAT_ENTRY_FREE {
            return Ok(());
        }
        let mut updates: Vec<(u32, u32)> = Vec::with_capacity(FAT_UPDATE_BATCH);
        let mut cur = first;
        let mut power = 1u32;
        let mut lam = 0u32;
        let mut tortoise = first;
        while cur >= 2 {
            if !self.valid_cluster(cur) {
                return Err(FsError::Corrupt);
            }
            let next = self.read_fat_entry_cached(drive, cur, &mut cache)?;
            updates.push((cur, FAT_ENTRY_FREE));
            if updates.len() >= FAT_UPDATE_BATCH {
                self.apply_fat_updates(drive, &mut updates)?;
                updates.clear();
            }
            if self.is_eoc(next) || next == 0 {
                break;
            }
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
        self.apply_fat_updates(drive, &mut updates)
    }

    pub(crate) fn cluster_chain(
        &self,
        drive: &dyn BlockDevice,
        first: u32,
        limit: usize,
    ) -> Result<Vec<u32>, FsError> {
        if first == 0 || limit == 0 {
            return Ok(Vec::new());
        }
        if !self.valid_cluster(first) {
            return Err(FsError::Corrupt);
        }
        if limit > MAX_CHAIN_CLUSTERS {
            return Err(FsError::NoSpace);
        }
        let max = limit.min(self.cluster_count as usize);
        let mut chain = Vec::with_capacity(max.min(4096));
        let mut cache = None;
        let mut cur = first;
        let mut power = 1usize;
        let mut lam = 0usize;
        let mut tortoise = first;
        for _ in 0..max {
            if !self.valid_cluster(cur) {
                return Err(FsError::Corrupt);
            }
            chain.push(cur);
            let next = self.read_fat_entry_cached(drive, cur, &mut cache)?;
            if self.is_eoc(next) || next == 0 {
                break;
            }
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
        Ok(chain)
    }

    pub fn free_bytes(&self, drive: &dyn BlockDevice) -> Result<u64, FsError> {
        let entries_per_sector: u32 = if self.is_fat32 { 128 } else { 256 };
        let width: usize = if self.is_fat32 { 4 } else { 2 };
        let limit = 2 + self.cluster_count;
        let mut buf = Vec::new();
        let mut free = 0u64;
        let mut sector = 0u32;
        while sector * entries_per_sector < limit {
            let needed = (limit - sector * entries_per_sector).div_ceil(entries_per_sector);
            let count = needed.min(32);
            let (lba, _) = self.fat_entry_loc(sector * entries_per_sector)?;
            buf.clear();
            buf.resize(count as usize * 512, 0);
            drive.read_sectors(lba, count, &mut buf)?;
            for chunk in 0..count {
                for entry in 0..entries_per_sector {
                    let cluster = (sector + chunk) * entries_per_sector + entry;
                    if cluster < 2 {
                        continue;
                    }
                    if cluster >= limit {
                        break;
                    }
                    let offset = chunk as usize * 512 + entry as usize * width;
                    let raw = if self.is_fat32 {
                        u32::from_le_bytes([
                            buf[offset],
                            buf[offset + 1],
                            buf[offset + 2],
                            buf[offset + 3],
                        ]) & FAT32_VALUE_MASK
                    } else {
                        u16::from_le_bytes([buf[offset], buf[offset + 1]]) as u32
                    };
                    if raw == FAT_ENTRY_FREE {
                        free += 1;
                    }
                }
            }
            sector += count;
        }
        Ok(free * self.sectors_per_cluster as u64 * 512)
    }
}
