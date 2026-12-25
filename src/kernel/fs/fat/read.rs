use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::volume::FileReader;
use crate::kernel::fs::FsError;
use super::{FatFile, FatFs};

pub(crate) struct FatReader {
    fs: FatFs,
    file: FatFile,
    cur_cluster: u32,
    sector_in_cluster: u32,
    byte_in_sector: u32,
    bytes_left: u64,
    offset: u64,
    finished: bool,
    cache: Vec<u8>,
    cache_offset: usize,
    fat_cache: Option<(u32, [u8; 512])>,
}

const READAHEAD_SECTORS: u32 = 128;

impl FatReader {
    pub(crate) fn new(fs: FatFs, file: FatFile) -> Self {
        let bytes_left = file.size as u64;
        Self {
            fs,
            file: file.clone(),
            cur_cluster: file.first_cluster,
            sector_in_cluster: 0,
            byte_in_sector: 0,
            bytes_left,
            offset: 0,
            finished: file.size == 0,
            cache: Vec::new(),
            cache_offset: 0,
            fat_cache: None,
        }
    }

    fn next_cached(&mut self, drive: &dyn BlockDevice, cluster: u32) -> Result<Option<u32>, FsError> {
        let value = self
            .fs
            .read_fat_entry_cached(drive, cluster, &mut self.fat_cache)?;
        if self.fs.is_eoc(value) || value == 0 {
            Ok(None)
        } else if self.fs.valid_cluster(value) {
            Ok(Some(value))
        } else {
            Err(FsError::Corrupt)
        }
    }

    #[allow(dead_code)]
    fn seek_to(&mut self, drive: &dyn BlockDevice, offset: u64) -> Result<(), FsError> {
        let cluster_bytes = self.fs.sectors_per_cluster as u64 * 512;
        if cluster_bytes == 0 || offset > self.file.size as u64 {
            self.finished = true;
            self.bytes_left = 0;
            self.offset = offset;
            return Ok(());
        }
        self.cur_cluster = self.file.first_cluster;
        self.sector_in_cluster = 0;
        self.byte_in_sector = 0;
        self.cache.clear();
        self.cache_offset = 0;
        self.fat_cache = None;
        self.finished = self.file.size == 0;
        self.offset = offset;
        self.bytes_left = self.file.size as u64 - offset;
        if offset == 0 {
            return Ok(());
        }
        if !self.fs.valid_cluster(self.cur_cluster) {
            return Err(FsError::Corrupt);
        }
        let mut clusters = offset / cluster_bytes;
        let mut power = 1u64;
        let mut lam = 0u64;
        let mut tortoise = self.cur_cluster;
        while clusters > 0 {
            let Some(next) = self.next_cached(drive, self.cur_cluster)? else {
                self.finished = true;
                self.bytes_left = 0;
                return Ok(());
            };
            self.cur_cluster = next;
            clusters -= 1;
            lam += 1;
            if self.cur_cluster == tortoise {
                return Err(FsError::Corrupt);
            }
            if lam == power {
                tortoise = self.cur_cluster;
                power = power.saturating_mul(2);
                lam = 0;
            }
        }
        let within = offset % cluster_bytes;
        self.sector_in_cluster = (within / 512) as u32;
        self.byte_in_sector = (within % 512) as u32;
        Ok(())
    }

    fn fill(&mut self, drive: &dyn BlockDevice) -> Result<(), FsError> {
        if self.bytes_left == 0 || self.finished {
            return Ok(());
        }
        if !self.fs.valid_cluster(self.cur_cluster) {
            return Err(FsError::Corrupt);
        }
        let in_cluster = self
            .fs
            .sectors_per_cluster
            .saturating_sub(self.sector_in_cluster);
        let by_bytes = self.bytes_left.div_ceil(512).min(u32::MAX as u64) as u32;
        let count = in_cluster.min(by_bytes).min(READAHEAD_SECTORS);
        if count == 0 {
            self.finished = true;
            return Ok(());
        }
        let lba = self
            .fs
            .cluster_to_lba(self.cur_cluster)?
            .checked_add(self.sector_in_cluster)
            .ok_or(FsError::Corrupt)?;
        self.cache.resize(count as usize * 512, 0);
        drive.read_sectors(lba, count, &mut self.cache)?;
        self.cache_offset = self.byte_in_sector as usize;
        self.byte_in_sector = 0;
        self.sector_in_cluster += count;
        if self.sector_in_cluster >= self.fs.sectors_per_cluster {
            self.sector_in_cluster = 0;
            match self.next_cached(drive, self.cur_cluster)? {
                Some(next) => self.cur_cluster = next,
                None => self.finished = true,
            }
        }
        Ok(())
    }
}

impl FileReader for FatReader {
    fn size(&self) -> u64 {
        self.file.size as u64
    }

    fn read(&mut self, drive: &dyn BlockDevice, buf: &mut [u8]) -> Result<usize, FsError> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.cache_offset >= self.cache.len() {
            self.cache.clear();
            self.cache_offset = 0;
            if self.bytes_left == 0 || self.finished {
                return Ok(0);
            }
            self.fill(drive)?;
        }
        let take = (self.bytes_left as usize)
            .min(buf.len())
            .min(self.cache.len() - self.cache_offset);
        if take == 0 {
            self.finished = true;
            return Ok(0);
        }
        buf[..take].copy_from_slice(&self.cache[self.cache_offset..self.cache_offset + take]);
        self.cache_offset += take;
        self.bytes_left -= take as u64;
        self.offset += take as u64;
        if self.bytes_left == 0 {
            self.finished = true;
        }
        Ok(take)
    }

    fn read_at(
        &mut self,
        drive: &dyn BlockDevice,
        offset: u64,
        buf: &mut [u8],
    ) -> Result<usize, FsError> {
        if offset != self.offset {
            self.seek_to(drive, offset)?;
        }
        self.read(drive, buf)
    }
}
