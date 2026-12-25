use alloc::vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::volume::FileReader;
use crate::kernel::fs::FsError;
use super::{fat, stream, Layout};
use super::stream::Stream;

pub struct ExFatReader {
    layout: Layout,
    stream: Stream,
    pos: u64,
    cluster: u32,
    cluster_index: u64,
}

impl ExFatReader {
    pub fn new(layout: Layout, stream: Stream) -> Self {
        Self {
            layout,
            stream,
            pos: 0,
            cluster: stream.first_cluster,
            cluster_index: 0,
        }
    }

    fn seek_cluster(&mut self, drive: &dyn BlockDevice, target: u64) -> Result<u32, FsError> {
        if target >= self.layout.cluster_count as u64 {
            return Err(FsError::Corrupt);
        }
        if target < self.cluster_index {
            self.cluster = self.stream.first_cluster;
            self.cluster_index = 0;
        }
        let mut power = 1u64;
        let mut lam = 0u64;
        let mut tortoise = self.cluster;
        while self.cluster_index < target {
            let next = fat::next(drive, &self.layout, self.cluster)?.ok_or(FsError::Corrupt)?;
            self.cluster = next;
            self.cluster_index += 1;
            lam += 1;
            if self.cluster == tortoise {
                return Err(FsError::Corrupt);
            }
            if lam == power {
                tortoise = self.cluster;
                power = power.saturating_mul(2);
                lam = 0;
            }
        }
        Ok(self.cluster)
    }

    fn read_at_inner(
        &mut self,
        drive: &dyn BlockDevice,
        offset: u64,
        buf: &mut [u8],
    ) -> Result<usize, FsError> {
        if buf.is_empty() || offset >= self.stream.data_len {
            return Ok(0);
        }
        if self.stream.data_len > self.layout.capacity_bytes() {
            return Err(FsError::Corrupt);
        }
        let available = self.stream.data_len - offset;
        let len = (buf.len() as u64).min(available) as usize;
        if self.stream.no_fat_chain {
            stream::read_contiguous(
                drive,
                &self.layout,
                self.stream.first_cluster,
                offset,
                &mut buf[..len],
            )?;
            return Ok(len);
        }
        let cluster_size = self.layout.cluster_size as u64;
        let mut done = 0usize;
        while done < len {
            let pos = offset.checked_add(done as u64).ok_or(FsError::Corrupt)?;
            let index = pos / cluster_size;
            let within = pos % cluster_size;
            let cluster = self.seek_cluster(drive, index)?;
            let base = self.layout.cluster_lba(cluster);
            let remaining = (cluster_size - within) as usize;
            let take = (len - done).min(remaining);
            if take == 0 {
                return Err(FsError::Corrupt);
            }
            let sector = (within / 512) as u32;
            let skip = (within % 512) as usize;
            if skip == 0 && take % 512 == 0 {
                drive.read_sectors(base + sector, (take / 512) as u32, &mut buf[done..done + take])?;
            } else {
                let count = (skip + take).div_ceil(512) as u32;
                let mut tmp = vec![0u8; count as usize * 512];
                drive.read_sectors(base + sector, count, &mut tmp)?;
                buf[done..done + take].copy_from_slice(&tmp[skip..skip + take]);
            }
            done += take;
        }
        Ok(len)
    }
}

impl FileReader for ExFatReader {
    fn size(&self) -> u64 {
        self.stream.data_len
    }

    fn read(&mut self, drive: &dyn BlockDevice, buf: &mut [u8]) -> Result<usize, FsError> {
        let got = self.read_at_inner(drive, self.pos, buf)?;
        self.pos += got as u64;
        Ok(got)
    }

    fn read_at(
        &mut self,
        drive: &dyn BlockDevice,
        offset: u64,
        buf: &mut [u8],
    ) -> Result<usize, FsError> {
        let got = self.read_at_inner(drive, offset, buf)?;
        self.pos = offset + got as u64;
        Ok(got)
    }
}
