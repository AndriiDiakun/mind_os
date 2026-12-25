use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::volume::FileWriter;
use crate::kernel::fs::FsError;
use super::{FatFs, LocatedEntry, ATTR_ARCHIVE, MAX_CHAIN_CLUSTERS};

const STREAM_BATCH_BYTES: u64 = 8 << 20;

pub(crate) struct FatWriter {
    fs: FatFs,
    located: LocatedEntry,
    chain: Vec<u32>,
    size: u64,
    reported: u64,
    cluster_bytes: u64,
    finished: bool,
}

impl FatWriter {
    pub(crate) fn create(
        fs: FatFs,
        drive: &dyn BlockDevice,
        dir: u32,
        name: &str,
    ) -> Result<Self, FsError> {
        let cluster_bytes = fs.sectors_per_cluster as u64 * 512;
        let existing = fs.locate_file(drive, dir, name)?;
        let (located, chain) = match existing {
            Some(entry) => {
                let first = entry.file.first_cluster;
                let limit = (entry.file.size as u64).div_ceil(cluster_bytes) as usize + 1;
                let chain = if first >= 2 && limit > 1 {
                    fs.cluster_chain(drive, first, limit)?
                } else {
                    Vec::new()
                };
                (entry, chain)
            }
            None => {
                fs.create_entry(drive, dir, name, ATTR_ARCHIVE, 0, 0)?;
                let located = fs.locate_file(drive, dir, name)?.ok_or(FsError::NotFound)?;
                (located, Vec::new())
            }
        };
        Ok(Self {
            cluster_bytes,
            fs,
            located,
            chain,
            size: 0,
            reported: 0,
            finished: false,
        })
    }
}

impl FileWriter for FatWriter {
    fn write(&mut self, drive: &dyn BlockDevice, buf: &[u8]) -> Result<usize, FsError> {
        if self.finished {
            return Err(FsError::WriteError);
        }
        if buf.is_empty() {
            return Ok(0);
        }
        let end = self
            .size
            .checked_add(buf.len() as u64)
            .ok_or(FsError::NoSpace)?;
        if end > u32::MAX as u64 {
            return Err(FsError::NoSpace);
        }
        let needed = end.div_ceil(self.cluster_bytes) as usize;
        if needed > MAX_CHAIN_CLUSTERS {
            return Err(FsError::NoSpace);
        }
        while self.chain.len() < needed {
            let remaining = needed - self.chain.len();
            let batch = ((STREAM_BATCH_BYTES / self.cluster_bytes) as usize)
                .max(1)
                .min(remaining);
            let Some(more) = self.fs.allocate_chain(drive, batch)? else {
                return Err(FsError::NoSpace);
            };
            if let Some(&last) = self.chain.last() {
                self.fs.write_fat_entry(drive, last, more[0])?;
            }
            self.chain.extend_from_slice(&more);
        }
        let first = *self.chain.first().ok_or(FsError::NoSpace)?;
        let mut done = 0usize;
        while done < buf.len() {
            let index = (self.size / self.cluster_bytes) as usize;
            let cluster = *self.chain.get(index).ok_or(FsError::NoSpace)?;
            let in_cluster = (self.size % self.cluster_bytes) as usize;
            let lba = self.fs.cluster_to_lba(cluster)?;
            let sector = (in_cluster / 512) as u32;
            let offset = in_cluster % 512;
            let remaining = buf.len() - done;
            if in_cluster == 0 && self.cluster_bytes as usize <= remaining {
                let mut run = 1usize;
                while index + run < self.chain.len()
                    && cluster.checked_add(run as u32) == Some(self.chain[index + run])
                    && (run + 1) as u64 * self.cluster_bytes <= remaining as u64
                {
                    run += 1;
                }
                let bytes = run * self.cluster_bytes as usize;
                let sectors = (bytes / 512) as u32;
                drive.write_sectors(lba, sectors, &buf[done..done + bytes])?;
                done += bytes;
                self.size += bytes as u64;
                continue;
            }
            let space = (self.cluster_bytes as usize - in_cluster).min(remaining);
            if offset == 0 && space >= 512 {
                let sectors = (space / 512) as u32;
                let bytes = sectors as usize * 512;
                drive.write_sectors(lba + sector, sectors, &buf[done..done + bytes])?;
                done += bytes;
                self.size += bytes as u64;
            } else {
                let mut data = [0u8; 512];
                drive.read_sector(lba + sector, &mut data)?;
                let count = space.min(512 - offset);
                data[offset..offset + count].copy_from_slice(&buf[done..done + count]);
                drive.write_sector(lba + sector, &data)?;
                done += count;
                self.size += count as u64;
            }
        }
        if self.size.saturating_sub(self.reported) >= 8 * 1024 * 1024 {
            self.fs
                .update_dir_entry(drive, &self.located, first, self.size as u32)?;
            self.reported = self.size;
        }
        Ok(buf.len())
    }

    fn reserve(&mut self, drive: &dyn BlockDevice, size: u64) -> Result<(), FsError> {
        if self.finished {
            return Err(FsError::WriteError);
        }
        if size > u32::MAX as u64 {
            return Err(FsError::NoSpace);
        }
        let needed = size.div_ceil(self.cluster_bytes) as usize;
        if needed > MAX_CHAIN_CLUSTERS {
            return Err(FsError::NoSpace);
        }
        while self.chain.len() < needed {
            let remaining = needed - self.chain.len();
            let batch = ((STREAM_BATCH_BYTES / self.cluster_bytes) as usize)
                .max(1)
                .min(remaining);
            let Some(more) = self.fs.allocate_chain(drive, batch)? else {
                return Err(FsError::NoSpace);
            };
            if let Some(&last) = self.chain.last() {
                self.fs.write_fat_entry(drive, last, more[0])?;
            }
            self.chain.extend_from_slice(&more);
        }
        let first = self.chain.first().copied().unwrap_or(0);
        self.fs.update_dir_entry(drive, &self.located, first, 0)?;
        self.reported = 0;
        Ok(())
    }

    fn finish(&mut self, drive: &dyn BlockDevice) -> Result<(), FsError> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        let needed = self.size.div_ceil(self.cluster_bytes) as usize;
        if needed == 0 {
            if let Some(&first) = self.chain.first() {
                self.fs.free_chain(drive, first)?;
            }
            self.chain.clear();
            self.fs.update_dir_entry(drive, &self.located, 0, 0)?;
            drive.sync();
            return Ok(());
        }
        if self.chain.len() > needed {
            let tail = self.chain[needed];
            self.chain.truncate(needed);
            let last = self.chain[needed - 1];
            self.fs.write_fat_entry(drive, last, self.fs.eoc())?;
            self.fs.free_chain(drive, tail)?;
        }
        let first = self.chain.first().copied().unwrap_or(0);
        self.fs
            .update_dir_entry(drive, &self.located, first, self.size as u32)?;
        drive.sync();
        Ok(())
    }
}
