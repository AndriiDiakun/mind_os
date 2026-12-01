use alloc::string::String;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::volume::FileReader;
use crate::kernel::fs::FsError;
use super::attr;
use super::boot::Boot;
use super::record::FileRecord;
use super::runlist::{self, Run};

const READAHEAD_BYTES: usize = 128 * 512;

pub struct NtfsReader {
    name: String,
    part_start: u32,
    cluster_size: u32,
    runs: Vec<Run>,
    resident: Option<Vec<u8>>,
    data_size: u64,
    initialized_size: u64,
    position: u64,
    cache: Vec<u8>,
    cache_offset: usize,
}

impl NtfsReader {
    pub fn open(
        record: &FileRecord,
        part_start: u32,
        boot: &Boot,
        name: String,
    ) -> Result<Self, FsError> {
        let Some(data) = attr::data(record) else {
            return Ok(Self::empty(name, part_start, boot));
        };
        if let Some(value) = &data.resident {
            return Ok(Self {
                name,
                part_start,
                cluster_size: boot.cluster_size,
                runs: Vec::new(),
                data_size: value.len() as u64,
                initialized_size: value.len() as u64,
                resident: Some(value.clone()),
                position: 0,
                cache: Vec::new(),
                cache_offset: 0,
            });
        }
        let Some(non_resident) = &data.non_resident else {
            return Err(FsError::Corrupt);
        };
        Ok(Self {
            name,
            part_start,
            cluster_size: boot.cluster_size,
            runs: non_resident.runs.clone(),
            resident: None,
            data_size: non_resident.data_size,
            initialized_size: non_resident.initialized_size,
            position: 0,
            cache: Vec::new(),
            cache_offset: 0,
        })
    }

    fn empty(name: String, part_start: u32, boot: &Boot) -> Self {
        Self {
            name,
            part_start,
            cluster_size: boot.cluster_size,
            runs: Vec::new(),
            resident: Some(Vec::new()),
            data_size: 0,
            initialized_size: 0,
            position: 0,
            cache: Vec::new(),
            cache_offset: 0,
        }
    }

    fn fill(&mut self, drive: &dyn BlockDevice) -> Result<(), FsError> {
        let remaining = self.data_size.saturating_sub(self.position);
        if remaining == 0 {
            return Ok(());
        }
        let take = remaining.min(READAHEAD_BYTES as u64) as usize;
        self.cache.clear();
        self.cache.resize(take, 0);
        let got = runlist::read_at(
            drive,
            self.part_start,
            self.cluster_size,
            &self.runs,
            self.position,
            self.data_size,
            &mut self.cache,
        )?;
        if got == 0 {
            self.cache.clear();
            return Ok(());
        }
        self.cache.truncate(got);
        let initialized = self.initialized_size.saturating_sub(self.position) as usize;
        if initialized < got {
            self.cache[initialized..].fill(0);
        }
        Ok(())
    }
}

impl FileReader for NtfsReader {
    fn name(&self) -> &str {
        &self.name
    }

    fn size(&self) -> u64 {
        self.data_size
    }

    fn read(&mut self, drive: &dyn BlockDevice, buf: &mut [u8]) -> Result<usize, FsError> {
        if buf.is_empty() {
            return Ok(0);
        }
        if let Some(resident) = &self.resident {
            let start = self.position.min(resident.len() as u64) as usize;
            let take = buf.len().min(resident.len() - start);
            buf[..take].copy_from_slice(&resident[start..start + take]);
            self.position += take as u64;
            return Ok(take);
        }
        if self.cache_offset >= self.cache.len() {
            self.cache_offset = 0;
            self.fill(drive)?;
            if self.cache.is_empty() {
                return Ok(0);
            }
        }
        let take = buf
            .len()
            .min(self.cache.len() - self.cache_offset)
            .min(self.data_size.saturating_sub(self.position) as usize);
        if take == 0 {
            return Ok(0);
        }
        buf[..take]
            .copy_from_slice(&self.cache[self.cache_offset..self.cache_offset + take]);
        self.cache_offset += take;
        self.position += take as u64;
        Ok(take)
    }

    fn read_at(
        &mut self,
        drive: &dyn BlockDevice,
        offset: u64,
        buf: &mut [u8],
    ) -> Result<usize, FsError> {
        if offset != self.position {
            self.position = offset;
            self.cache.clear();
            self.cache_offset = 0;
        }
        self.read(drive, buf)
    }
}
