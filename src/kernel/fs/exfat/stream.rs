use alloc::vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::FsError;
use super::{fat, Layout};

#[derive(Clone, Copy, Debug)]
pub struct Stream {
    pub first_cluster: u32,
    pub data_len: u64,
    pub valid_len: u64,
    pub no_fat_chain: bool,
}

pub struct Cursor {
    stream: Stream,
    cluster: u32,
    index: u64,
    done: bool,
}

impl Cursor {
    pub fn new(stream: Stream) -> Self {
        Self {
            stream,
            cluster: stream.first_cluster,
            index: 0,
            done: stream.first_cluster < 2 || stream.data_len == 0,
        }
    }

    pub fn cluster(&self) -> u32 {
        self.cluster
    }

    pub fn done(&self) -> bool {
        self.done
    }

    pub fn advance(&mut self, drive: &dyn BlockDevice, layout: &Layout) -> Result<bool, FsError> {
        if self.done {
            return Ok(false);
        }
        if self.stream.data_len != u64::MAX
            && (self.index + 1) * layout.cluster_size as u64 >= self.stream.data_len
        {
            self.done = true;
            return Ok(false);
        }
        if self.index + 1 >= layout.cluster_count as u64 {
            self.done = true;
            return Ok(false);
        }
        let next = if self.stream.no_fat_chain {
            self.cluster + 1
        } else {
            match fat::next(drive, layout, self.cluster)? {
                Some(value) => value,
                None => {
                    self.done = true;
                    return Ok(false);
                }
            }
        };
        if !layout.valid_cluster(next) {
            self.done = true;
            return Ok(false);
        }
        self.cluster = next;
        self.index += 1;
        Ok(true)
    }
}

pub fn read_contiguous(
    drive: &dyn BlockDevice,
    layout: &Layout,
    first_cluster: u32,
    offset: u64,
    buf: &mut [u8],
) -> Result<(), FsError> {
    let cluster_size = layout.cluster_size as u64;
    let mut pos = offset;
    let mut done = 0usize;
    while done < buf.len() {
        let index = pos / cluster_size;
        let within = pos % cluster_size;
        let cluster = first_cluster as u64 + index;
        if cluster > layout.last_cluster() as u64 {
            return Err(FsError::Corrupt);
        }
        let base = layout.cluster_lba(cluster as u32);
        let remaining = (cluster_size - within) as usize;
        let take = (buf.len() - done).min(remaining);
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
        pos += take as u64;
        done += take;
    }
    Ok(())
}

pub fn write_contiguous(
    drive: &dyn BlockDevice,
    layout: &Layout,
    first_cluster: u32,
    offset: u64,
    buf: &[u8],
) -> Result<(), FsError> {
    let cluster_size = layout.cluster_size as u64;
    let mut pos = offset;
    let mut done = 0usize;
    while done < buf.len() {
        let index = pos / cluster_size;
        let within = pos % cluster_size;
        let cluster = first_cluster as u64 + index;
        if cluster > layout.last_cluster() as u64 {
            return Err(FsError::Corrupt);
        }
        let base = layout.cluster_lba(cluster as u32);
        let remaining = (cluster_size - within) as usize;
        let take = (buf.len() - done).min(remaining);
        let sector = (within / 512) as u32;
        let skip = (within % 512) as usize;
        if skip == 0 && take % 512 == 0 {
            drive.write_sectors(base + sector, (take / 512) as u32, &buf[done..done + take])?;
        } else {
            let count = (skip + take).div_ceil(512) as u32;
            let mut tmp = vec![0u8; count as usize * 512];
            drive.read_sectors(base + sector, count, &mut tmp)?;
            tmp[skip..skip + take].copy_from_slice(&buf[done..done + take]);
            drive.write_sectors(base + sector, count, &tmp)?;
        }
        pos += take as u64;
        done += take;
    }
    Ok(())
}

pub fn write_clusters(
    drive: &dyn BlockDevice,
    layout: &Layout,
    clusters: &[u32],
    data: &[u8],
) -> Result<(), FsError> {
    let cluster_size = layout.cluster_size as usize;
    let mut pos = 0usize;
    for &cluster in clusters {
        if pos >= data.len() {
            break;
        }
        let base = layout.cluster_lba(cluster);
        let take = (data.len() - pos).min(cluster_size);
        let full = take / 512;
        if full > 0 {
            drive.write_sectors(base, full as u32, &data[pos..pos + full * 512])?;
        }
        let rem = take % 512;
        if rem > 0 {
            let mut sector = [0u8; 512];
            sector[..rem].copy_from_slice(&data[pos + full * 512..pos + take]);
            drive.write_sector(base + full as u32, &sector)?;
        }
        let zero = [0u8; 512];
        let start = (take.div_ceil(512)) as u32;
        for sector in start..layout.sectors_per_cluster {
            drive.write_sector(base + sector, &zero)?;
        }
        pos += take;
    }
    Ok(())
}
