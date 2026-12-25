use crate::kernel::fs::FsError;
use super::boot::Boot;

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub sectors_per_cluster: u32,
    pub cluster_size: u32,
    pub cluster_count: u32,
    pub fat_lba: u32,
    pub fat_sectors: u32,
    pub cluster_heap_lba: u32,
}

impl Layout {
    pub fn new(part_start: u32, boot: &Boot) -> Result<Self, FsError> {
        let active = if boot.number_of_fats == 2 {
            (boot.volume_flags & 1) as u32
        } else {
            0
        };
        let fat_lba = part_start
            .checked_add(boot.fat_offset)
            .and_then(|value| value.checked_add(active * boot.fat_length))
            .ok_or(FsError::Corrupt)?;
        let cluster_heap_lba = part_start
            .checked_add(boot.cluster_heap_offset)
            .ok_or(FsError::Corrupt)?;
        let heap_end = cluster_heap_lba as u64
            + boot.cluster_count as u64 * boot.sectors_per_cluster as u64;
        if heap_end > u32::MAX as u64 {
            return Err(FsError::UnsupportedFeature);
        }
        Ok(Self {
            sectors_per_cluster: boot.sectors_per_cluster,
            cluster_size: boot.cluster_size,
            cluster_count: boot.cluster_count,
            fat_lba,
            fat_sectors: boot.fat_length,
            cluster_heap_lba,
        })
    }

    pub fn cluster_lba(&self, cluster: u32) -> u32 {
        if cluster < 2 {
            return self.cluster_heap_lba;
        }
        self.cluster_heap_lba + (cluster - 2) * self.sectors_per_cluster
    }

    pub fn valid_cluster(&self, cluster: u32) -> bool {
        cluster >= 2 && cluster <= self.cluster_count.saturating_add(1)
    }

    pub fn last_cluster(&self) -> u32 {
        self.cluster_count.saturating_add(1)
    }

    pub fn capacity_bytes(&self) -> u64 {
        self.cluster_count as u64 * self.cluster_size as u64
    }

    pub fn zero_cluster(&self, drive: &dyn crate::kernel::drivers::block::BlockDevice, cluster: u32) -> Result<(), FsError> {
        let base = self.cluster_lba(cluster);
        let zero = [0u8; 512];
        for sector in 0..self.sectors_per_cluster {
            drive.write_sector(base + sector, &zero)?;
        }
        Ok(())
    }
}
