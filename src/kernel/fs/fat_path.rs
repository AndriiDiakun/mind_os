use alloc::vec;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::fat::{
    FatFile, FatFs, ATTR_DIRECTORY, ATTR_LFN, DIR_DELETED_MARK, MAX_CHAIN_CLUSTERS,
};
use crate::kernel::fs::{name_matches, FsError};

const MAX_DIR_SECTORS: usize = 65_536;

fn split_path(path: &str) -> Option<(&str, &str)> {
    let trimmed = path.trim_matches(|c| c == '\\' || c == '/');
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.rfind(|c| c == '\\' || c == '/') {
        Some(position) => Some((&trimmed[..position], &trimmed[position + 1..])),
        None => Some(("", trimmed)),
    }
}

impl FatFs {
    fn read_entry_limited(
        &self,
        drive: &dyn BlockDevice,
        file: &FatFile,
        limit: u64,
    ) -> Result<Vec<u8>, FsError> {
        if file.is_dir || file.size == 0 {
            return Ok(Vec::new());
        }
        if file.size as u64 > limit {
            return Err(FsError::BufferTooSmall);
        }
        if !self.valid_cluster(file.first_cluster) {
            return Err(FsError::Corrupt);
        }
        let cluster_bytes = self.sectors_per_cluster as usize * 512;
        if cluster_bytes == 0 {
            return Err(FsError::Corrupt);
        }
        let needed = (file.size as usize).div_ceil(cluster_bytes);
        if needed > MAX_CHAIN_CLUSTERS {
            return Err(FsError::BufferTooSmall);
        }
        let chain = self.cluster_chain(drive, file.first_cluster, needed)?;
        if chain.len() < needed {
            return Err(FsError::ReadError);
        }
        let mut out = Vec::new();
        out.try_reserve_exact(file.size as usize)
            .map_err(|_| FsError::NoSpace)?;
        let mut remaining = file.size as usize;
        let mut buf = vec![0u8; cluster_bytes];
        for &file_cluster in chain.iter() {
            let lba = self.cluster_to_lba(file_cluster)?;
            drive.read_sectors(lba, self.sectors_per_cluster, &mut buf)?;
            let take = remaining.min(cluster_bytes);
            out.extend_from_slice(&buf[..take]);
            remaining -= take;
            if remaining == 0 {
                break;
            }
        }
        Ok(out)
    }

    pub fn find_dir(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
        name: &str,
    ) -> Result<Option<FatFile>, FsError> {
        Ok(self
            .entries_with_slots(drive, cluster)?
            .into_iter()
            .map(|entry| entry.file)
            .find(|file| {
                file.is_dir
                    && (name_matches(&file.name, name) || name_matches(&file.short_name, name))
            }))
    }

    pub fn create_dir(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
        name: &str,
    ) -> Result<u32, FsError> {
        if let Some(existing) = self.find_dir(drive, cluster, name)? {
            return Ok(existing.first_cluster);
        }
        let Some(chain) = self.allocate_chain(drive, 1)? else {
            return Err(FsError::NoSpace);
        };
        let new_cluster = chain[0];
        let zero = [0u8; 512];
        let base = self.cluster_to_lba(new_cluster)?;
        for sector in 0..self.sectors_per_cluster {
            let lba = base.checked_add(sector).ok_or(FsError::Corrupt)?;
            drive.write_sector(lba, &zero)?;
        }
        let parent = if cluster != 0 {
            cluster
        } else if self.is_fat32 {
            self.root_cluster
        } else {
            0
        };
        self.write_dot_entries(drive, new_cluster, parent)?;
        if let Err(err) = self.create_entry(drive, cluster, name, ATTR_DIRECTORY, new_cluster, 0) {
            let _ = self.free_chain(drive, new_cluster);
            return Err(err);
        }
        Ok(new_cluster)
    }

    pub fn ensure_dir_path(&self, drive: &dyn BlockDevice, path: &str) -> Result<u32, FsError> {
        let mut cluster = 0;
        for segment in path.split(|c| c == '\\' || c == '/') {
            if segment.is_empty() {
                continue;
            }
            cluster = self.create_dir(drive, cluster, segment)?;
        }
        Ok(cluster)
    }

    pub fn write_file_path(
        &self,
        drive: &dyn BlockDevice,
        path: &str,
        data: &[u8],
    ) -> Result<(), FsError> {
        let (dir, name) = split_path(path).ok_or(FsError::NotFound)?;
        let cluster = self.ensure_dir_path(drive, dir)?;
        self.write_file(drive, cluster, name, data)
    }

    pub fn read_file_path_limited(
        &self,
        drive: &dyn BlockDevice,
        path: &str,
        limit: u64,
    ) -> Result<Vec<u8>, FsError> {
        let (dir, name) = split_path(path).ok_or(FsError::NotFound)?;
        let cluster = self.resolve_dir_path(drive, dir)?;
        let entry = self
            .locate_file(drive, cluster, name)?
            .ok_or(FsError::NotFound)?;
        self.read_entry_limited(drive, &entry.file, limit)
    }

    pub fn delete_file_path(&self, drive: &dyn BlockDevice, path: &str) -> Result<(), FsError> {
        let (dir, name) = split_path(path).ok_or(FsError::NotFound)?;
        let cluster = self.resolve_dir_path(drive, dir)?;
        self.delete_file(drive, cluster, name)
    }

    fn resolve_dir_path(&self, drive: &dyn BlockDevice, path: &str) -> Result<u32, FsError> {
        let mut cluster = 0;
        for segment in path.split(|c| c == '\\' || c == '/') {
            if segment.is_empty() {
                continue;
            }
            let dir = self
                .find_dir(drive, cluster, segment)?
                .ok_or(FsError::DirNotFound)?;
            cluster = dir.first_cluster;
        }
        Ok(cluster)
    }

    pub(crate) fn delete_file(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
        name: &str,
    ) -> Result<(), FsError> {
        self.delete_entry(drive, cluster, name, false)
    }

    pub(crate) fn delete_dir(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
        name: &str,
    ) -> Result<(), FsError> {
        self.delete_entry(drive, cluster, name, true)
    }

    fn delete_entry(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
        name: &str,
        want_dir: bool,
    ) -> Result<(), FsError> {
        let located = self
            .entries_with_slots(drive, cluster)?
            .into_iter()
            .find(|entry| {
                name_matches(&entry.file.name, name) || name_matches(&entry.file.short_name, name)
            })
            .ok_or(FsError::NotFound)?;
        if located.file.is_dir != want_dir {
            return Err(if want_dir {
                FsError::NotDir
            } else {
                FsError::IsDir
            });
        }
        if want_dir {
            if located.file.first_cluster < 2 {
                return Err(FsError::Corrupt);
            }
            if !self
                .entries_with_slots(drive, located.file.first_cluster)?
                .is_empty()
            {
                return Err(FsError::DirNotEmpty);
            }
        }
        let sectors = self.directory_sectors(drive, cluster)?;
        let position = sectors
            .iter()
            .position(|lba| *lba == located.lba)
            .ok_or(FsError::ReadError)?;
        let target = position * 16 + located.index;
        let mut index = target;
        let mut sector_pos = index / 16;
        let mut buf = [0u8; 512];
        drive.read_sector(sectors[sector_pos], &mut buf)?;
        buf[(index % 16) * 32] = DIR_DELETED_MARK;
        loop {
            if index == 0 {
                drive.write_sector(sectors[sector_pos], &buf)?;
                break;
            }
            let previous = index - 1;
            let previous_pos = previous / 16;
            if previous_pos != sector_pos {
                drive.write_sector(sectors[sector_pos], &buf)?;
                sector_pos = previous_pos;
                drive.read_sector(sectors[sector_pos], &mut buf)?;
            }
            let slot = previous % 16;
            if buf[slot * 32 + 11] != ATTR_LFN {
                drive.write_sector(sectors[sector_pos], &buf)?;
                break;
            }
            buf[slot * 32] = DIR_DELETED_MARK;
            index = previous;
        }
        if located.file.first_cluster >= 2 {
            self.free_chain(drive, located.file.first_cluster)?;
        }
        Ok(())
    }

    fn directory_sectors(
        &self,
        drive: &dyn BlockDevice,
        cluster: u32,
    ) -> Result<Vec<u32>, FsError> {
        let mut sectors = Vec::new();
        if !self.is_fat32 && cluster == 0 {
            let count = (self.root_entries * 32 + 511) / 512;
            for sector in 0..count {
                let lba = self
                    .root_dir_lba
                    .checked_add(sector)
                    .ok_or(FsError::Corrupt)?;
                if sectors.len() >= MAX_DIR_SECTORS {
                    return Err(FsError::BufferTooSmall);
                }
                sectors.push(lba);
            }
            return Ok(sectors);
        }
        let mut current = if cluster == 0 {
            self.root_cluster
        } else {
            cluster
        };
        if !self.valid_cluster(current) {
            return Err(FsError::Corrupt);
        }
        let mut power = 1u32;
        let mut lam = 0u32;
        let mut tortoise = current;
        loop {
            if !self.valid_cluster(current) {
                return Err(FsError::Corrupt);
            }
            let base = self.cluster_to_lba(current)?;
            for sector in 0..self.sectors_per_cluster {
                if sectors.len() >= MAX_DIR_SECTORS {
                    return Err(FsError::BufferTooSmall);
                }
                let lba = base.checked_add(sector).ok_or(FsError::Corrupt)?;
                sectors.push(lba);
            }
            let Some(next) = self.next_cluster(drive, current)? else {
                break;
            };
            if !self.valid_cluster(next) {
                return Err(FsError::Corrupt);
            }
            current = next;
            lam += 1;
            if current == tortoise {
                return Err(FsError::Corrupt);
            }
            if lam == power {
                tortoise = current;
                power = power.saturating_mul(2);
                lam = 0;
            }
        }
        Ok(sectors)
    }
}
