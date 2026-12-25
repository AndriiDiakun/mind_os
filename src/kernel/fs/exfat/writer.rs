use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::entry::NodeId;
use crate::kernel::fs::volume::FileWriter;
use crate::kernel::fs::FsError;
use super::clusters::{cluster_size, MAX_STREAM_CLUSTERS};
use super::bitmap::Bitmap;
use super::dir::{self, EntryPos, EntrySet};
use super::entry::{self, ATTR_ARCHIVE};
use super::fat::{self, FAT_EOC};
use super::layout::Layout;
use super::stream::Stream;
use super::write::insert_set;
use super::ExFat;

const STREAM_BATCH_BYTES: u64 = 8 * 1024 * 1024;
const PUBLISH_BYTES: u64 = 8 * 1024 * 1024;
const FREE_CHUNK: u32 = 4096;

enum Tail {
    Range { first: u32, count: u32 },
    Clusters(Vec<u32>),
}

enum Chain {
    Contiguous { first: u32, len: u32 },
    Fragmented { clusters: Vec<u32> },
}

impl Chain {
    fn empty() -> Self {
        Self::Contiguous { first: 0, len: 0 }
    }

    fn len(&self) -> u32 {
        match self {
            Self::Contiguous { len, .. } => *len,
            Self::Fragmented { clusters } => clusters.len() as u32,
        }
    }

    fn first(&self) -> u32 {
        match self {
            Self::Contiguous { first, len } => {
                if *len == 0 {
                    0
                } else {
                    *first
                }
            }
            Self::Fragmented { clusters } => clusters.first().copied().unwrap_or(0),
        }
    }

    fn get(&self, index: u32) -> Option<u32> {
        match self {
            Self::Contiguous { first, len } => {
                if index < *len {
                    first.checked_add(index)
                } else {
                    None
                }
            }
            Self::Fragmented { clusters } => clusters.get(index as usize).copied(),
        }
    }

    fn contiguous(&self) -> bool {
        matches!(self, Self::Contiguous { .. })
    }

    fn push(&mut self, batch: &[u32]) -> bool {
        if batch.is_empty() {
            return self.contiguous();
        }
        match self {
            Self::Contiguous { first, len } => {
                let joins = *len == 0 || batch[0] == first.saturating_add(*len);
                let runs = batch
                    .windows(2)
                    .all(|pair| pair[0].checked_add(1) == Some(pair[1]));
                if *len == 0 {
                    *first = batch[0];
                }
                if joins && runs {
                    *len += batch.len() as u32;
                    return true;
                }
                let mut clusters = Vec::with_capacity(*len as usize + batch.len());
                for index in 0..*len {
                    clusters.push(first.saturating_add(index));
                }
                clusters.extend_from_slice(batch);
                *self = Self::Fragmented { clusters };
                false
            }
            Self::Fragmented { clusters } => {
                clusters.extend_from_slice(batch);
                false
            }
        }
    }

    fn take_tail(&mut self, needed: u32) -> Option<Tail> {
        match self {
            Self::Contiguous { first, len } => {
                if *len <= needed {
                    return None;
                }
                let tail = Tail::Range {
                    first: first.saturating_add(needed),
                    count: *len - needed,
                };
                *len = needed;
                Some(tail)
            }
            Self::Fragmented { clusters } => {
                if (clusters.len() as u32) <= needed {
                    return None;
                }
                Some(Tail::Clusters(clusters.split_off(needed as usize)))
            }
        }
    }
}

pub struct ExFatWriter {
    layout: Layout,
    bitmap: Bitmap,
    slots: Vec<EntryPos>,
    raw: Vec<[u8; 32]>,
    chain: Chain,
    linked: u32,
    size: u64,
    reported: u64,
    finished: bool,
}

impl ExFatWriter {
    pub(crate) fn create(
        fs: &ExFat,
        drive: &dyn BlockDevice,
        dir_node: NodeId,
        name: &str,
    ) -> Result<Self, FsError> {
        let node = fs.node(dir_node)?;
        if !node.is_dir {
            return Err(FsError::DirNotFound);
        }
        let name = name.trim();
        let units = entry::encode_name(name)?;
        let hash = fs.upcase.name_hash(&units);
        let existing = dir::find_set(drive, &fs.layout, &fs.upcase, node.stream, name)?;
        if existing.as_ref().is_some_and(|set| set.is_dir()) {
            return Err(FsError::Exists);
        }
        let (slots, raw, chain, linked) = match existing {
            Some(set) => {
                let (chain, linked) = existing_chain(fs, drive, &set)?;
                (set.slots, set.raw, chain, linked)
            }
            None => {
                let empty = Stream {
                    first_cluster: 0,
                    data_len: 0,
                    valid_len: 0,
                    no_fat_chain: false,
                };
                let entries = dir::build_set(&units, hash, ATTR_ARCHIVE, empty);
                let (slots, _) = insert_set(fs, drive, dir_node, node.stream, &entries)?;
                (slots, entries, Chain::empty(), 0)
            }
        };
        Ok(Self {
            layout: fs.layout,
            bitmap: fs.bitmap,
            slots,
            raw,
            chain,
            linked,
            size: 0,
            reported: 0,
            finished: false,
        })
    }

    fn extend(&mut self, drive: &dyn BlockDevice, needed: u32) -> Result<(), FsError> {
        let cluster_bytes = cluster_size(&self.layout);
        while self.chain.len() < needed {
            let remaining = needed - self.chain.len();
            let batch = ((STREAM_BATCH_BYTES / cluster_bytes) as u32)
                .max(1)
                .min(remaining);
            let hint = match self.chain.get(self.chain.len().wrapping_sub(1)) {
                Some(last) => last.saturating_add(1),
                None => 2,
            };
            let Some(more) = self.bitmap.allocate(drive, &self.layout, batch, hint)? else {
                return Err(FsError::NoSpace);
            };
            let before = self.chain.len();
            if self.chain.push(&more) {
                continue;
            }
            let from = if self.linked == 0 {
                0
            } else {
                before.saturating_sub(1)
            };
            self.link(drive, from)?;
            self.linked = self.chain.len();
        }
        Ok(())
    }

    fn link(&self, drive: &dyn BlockDevice, from: u32) -> Result<(), FsError> {
        let len = self.chain.len();
        if len == 0 {
            return Ok(());
        }
        for index in from.min(len - 1)..len - 1 {
            let current = self.chain.get(index).ok_or(FsError::Corrupt)?;
            let next = self.chain.get(index + 1).ok_or(FsError::Corrupt)?;
            fat::write(drive, &self.layout, current, next)?;
        }
        let last = self.chain.get(len - 1).ok_or(FsError::Corrupt)?;
        fat::write(drive, &self.layout, last, FAT_EOC)
    }

    fn publish(&mut self, drive: &dyn BlockDevice) -> Result<(), FsError> {
        let stream = Stream {
            first_cluster: self.chain.first(),
            data_len: self.size,
            valid_len: self.size,
            no_fat_chain: self.chain.contiguous(),
        };
        dir::refresh_stream(&mut self.raw, stream);
        dir::write_set(drive, &self.slots, &self.raw)
    }

    fn free_range(&self, drive: &dyn BlockDevice, first: u32, count: u32) -> Result<(), FsError> {
        let mut buffer = Vec::with_capacity(FREE_CHUNK as usize);
        let mut start = first;
        let mut left = count;
        while left > 0 {
            let take = left.min(FREE_CHUNK);
            buffer.clear();
            buffer.extend(start..start + take);
            self.bitmap.free_many(drive, &self.layout, &buffer)?;
            start += take;
            left -= take;
        }
        Ok(())
    }
}

impl FileWriter for ExFatWriter {
    fn write(&mut self, drive: &dyn BlockDevice, buf: &[u8]) -> Result<usize, FsError> {
        if self.finished {
            return Err(FsError::WriteError);
        }
        if buf.is_empty() {
            return Ok(0);
        }
        let cluster_bytes = cluster_size(&self.layout);
        let end = self
            .size
            .checked_add(buf.len() as u64)
            .ok_or(FsError::NoSpace)?;
        let needed = end.div_ceil(cluster_bytes);
        if needed > self.layout.cluster_count as u64 || needed > MAX_STREAM_CLUSTERS {
            return Err(FsError::NoSpace);
        }
        self.extend(drive, needed as u32)?;
        let mut done = 0usize;
        while done < buf.len() {
            let index = (self.size / cluster_bytes) as u32;
            let cluster = self.chain.get(index).ok_or(FsError::NoSpace)?;
            let in_cluster = (self.size % cluster_bytes) as usize;
            let lba = self.layout.cluster_lba(cluster);
            let remaining = buf.len() - done;
            if in_cluster == 0 && remaining >= cluster_bytes as usize {
                let mut run = 1u32;
                while let Some(next) = self.chain.get(index + run) {
                    if next != cluster.saturating_add(run)
                        || (run as usize + 1) * cluster_bytes as usize > remaining
                    {
                        break;
                    }
                    run += 1;
                }
                let bytes = run as usize * cluster_bytes as usize;
                drive.write_sectors(lba, (bytes / 512) as u32, &buf[done..done + bytes])?;
                done += bytes;
                self.size += bytes as u64;
                continue;
            }
            let sector = (in_cluster / 512) as u32;
            let offset = in_cluster % 512;
            let space = (cluster_bytes as usize - in_cluster).min(remaining);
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
        if self.size.saturating_sub(self.reported) >= PUBLISH_BYTES {
            self.publish(drive)?;
            self.reported = self.size;
        }
        Ok(buf.len())
    }

    fn reserve(&mut self, drive: &dyn BlockDevice, size: u64) -> Result<(), FsError> {
        if self.finished {
            return Err(FsError::WriteError);
        }
        let needed = size.div_ceil(cluster_size(&self.layout));
        if needed > self.layout.cluster_count as u64 || needed > MAX_STREAM_CLUSTERS {
            return Err(FsError::NoSpace);
        }
        self.extend(drive, needed as u32)?;
        self.publish(drive)?;
        self.reported = self.size;
        Ok(())
    }

    fn finish(&mut self, drive: &dyn BlockDevice) -> Result<(), FsError> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        let needed = self.size.div_ceil(cluster_size(&self.layout)) as u32;
        if self.chain.len() > needed {
            let last = self.chain.get(needed.wrapping_sub(1));
            let tail = self.chain.take_tail(needed);
            if !self.chain.contiguous() {
                if let Some(cluster) = last {
                    fat::write(drive, &self.layout, cluster, FAT_EOC)?;
                }
            }
            match tail {
                Some(Tail::Range { first, count }) => self.free_range(drive, first, count)?,
                Some(Tail::Clusters(clusters)) => {
                    self.bitmap.free_many(drive, &self.layout, &clusters)?
                }
                None => {}
            }
        }
        self.publish(drive)?;
        drive.sync();
        Ok(())
    }
}


fn existing_chain(
    fs: &ExFat,
    drive: &dyn BlockDevice,
    set: &EntrySet,
) -> Result<(Chain, u32), FsError> {
    if set.data_len == 0 || set.first_cluster < 2 {
        return Ok((Chain::empty(), 0));
    }
    let count = set.data_len.div_ceil(cluster_size(&fs.layout));
    if count == 0 || count > fs.layout.cluster_count as u64 || count > MAX_STREAM_CLUSTERS {
        return Err(FsError::Corrupt);
    }
    let count = count as u32;
    if set.no_fat_chain {
        if set.first_cluster as u64 + count as u64 - 1 > fs.layout.last_cluster() as u64 {
            return Err(FsError::Corrupt);
        }
        return Ok((
            Chain::Contiguous {
                first: set.first_cluster,
                len: count,
            },
            0,
        ));
    }
    let clusters = fat::collect_chain(drive, &fs.layout, set.first_cluster, count as u64)?;
    if clusters.len() as u32 != count {
        return Err(FsError::Corrupt);
    }
    Ok((Chain::Fragmented { clusters }, count))
}
