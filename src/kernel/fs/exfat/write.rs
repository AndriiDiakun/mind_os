use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::entry::NodeId;
use crate::kernel::fs::FsError;
use super::dir::{self, EntryPos, EntrySet};
use super::entry::{self, ATTR_ARCHIVE, ATTR_DIRECTORY};
use super::fat::{self, FAT_EOC};
use super::stream::{self, Stream};
use super::ExFat;

const MAX_DIR_BYTES: u64 = 256 * 1024 * 1024;
const INSERT_ATTEMPTS: usize = 4;

struct Allocation {
    clusters: Vec<u32>,
    excess: Vec<u32>,
}

fn cluster_size(fs: &ExFat) -> u64 {
    fs.layout.cluster_size as u64
}

fn stream_clusters(
    fs: &ExFat,
    drive: &dyn BlockDevice,
    stream: Stream,
) -> Result<Vec<u32>, FsError> {
    if stream.first_cluster < 2 || stream.data_len == 0 {
        return Ok(Vec::new());
    }
    let count = if stream.data_len == u64::MAX {
        MAX_DIR_BYTES.div_ceil(cluster_size(fs)).max(1)
    } else {
        stream.data_len.div_ceil(cluster_size(fs))
    };
    if stream.no_fat_chain {
        let mut clusters = Vec::with_capacity(count as usize);
        for index in 0..count {
            let cluster = stream.first_cluster as u64 + index;
            if cluster > fs.layout.last_cluster() as u64 {
                return Err(FsError::Corrupt);
            }
            clusters.push(cluster as u32);
        }
        return Ok(clusters);
    }
    let mut clusters = fat::collect_chain(drive, &fs.layout, stream.first_cluster, count)?;
    if stream.data_len != u64::MAX {
        if (clusters.len() as u64) < count {
            return Err(FsError::Corrupt);
        }
        clusters.truncate(count as usize);
    } else {
        clusters.truncate(count as usize);
    }
    Ok(clusters)
}

fn allocate(
    fs: &ExFat,
    drive: &dyn BlockDevice,
    old: Option<&EntrySet>,
    needed: u32,
) -> Result<Allocation, FsError> {
    let old_clusters = match old {
        Some(set) => stream_clusters(fs, drive, set.stream())?,
        None => Vec::new(),
    };
    if old_clusters.len() >= needed as usize {
        let mut clusters = old_clusters;
        let excess = clusters.split_off(needed as usize);
        return Ok(Allocation { clusters, excess });
    }
    let extra = needed - old_clusters.len() as u32;
    let hint = old_clusters
        .last()
        .copied()
        .unwrap_or(fs.root.first_cluster);
    let Some(mut more) = fs.bitmap.allocate(drive, &fs.layout, extra, hint)? else {
        return Err(FsError::NoSpace);
    };
    let mut clusters = old_clusters;
    clusters.append(&mut more);
    Ok(Allocation {
        clusters,
        excess: Vec::new(),
    })
}

fn finalize_chain(fs: &ExFat, drive: &dyn BlockDevice, clusters: &[u32]) -> Result<bool, FsError> {
    if clusters.is_empty() {
        return Ok(false);
    }
    let contiguous = clusters.windows(2).all(|pair| pair[1] == pair[0] + 1);
    if contiguous {
        return Ok(true);
    }
    for pair in clusters.windows(2) {
        fat::write(drive, &fs.layout, pair[0], pair[1])?;
    }
    fat::write(drive, &fs.layout, clusters[clusters.len() - 1], FAT_EOC)?;
    Ok(false)
}

fn free_clusters(fs: &ExFat, drive: &dyn BlockDevice, clusters: &[u32]) -> Result<(), FsError> {
    if clusters.is_empty() {
        return Ok(());
    }
    fs.bitmap.free_many(drive, &fs.layout, clusters)
}

fn extend_dir(fs: &ExFat, drive: &dyn BlockDevice, stream: Stream) -> Result<Stream, FsError> {
    let size = cluster_size(fs);
    if stream.data_len != u64::MAX && stream.data_len + size > MAX_DIR_BYTES {
        return Err(FsError::NoSpace);
    }
    let clusters = stream_clusters(fs, drive, stream)?;
    let last = *clusters.last().ok_or(FsError::Corrupt)?;
    let Some(mut extra) = fs
        .bitmap
        .allocate(drive, &fs.layout, 1, last.saturating_add(1))?
    else {
        return Err(FsError::NoSpace);
    };
    let cluster = extra.remove(0);
    let contiguous = stream.no_fat_chain && cluster == last + 1;
    if !contiguous {
        for pair in clusters.windows(2) {
            fat::write(drive, &fs.layout, pair[0], pair[1])?;
        }
        fat::write(drive, &fs.layout, last, cluster)?;
    }
    fat::write(drive, &fs.layout, cluster, FAT_EOC)?;
    fs.layout.zero_cluster(drive, cluster)?;
    let data_len = if stream.data_len == u64::MAX {
        u64::MAX
    } else {
        stream.data_len + size
    };
    Ok(Stream {
        first_cluster: stream.first_cluster,
        data_len,
        valid_len: data_len,
        no_fat_chain: contiguous,
    })
}

fn insert_set(
    fs: &ExFat,
    drive: &dyn BlockDevice,
    dir_node: NodeId,
    dir_stream: Stream,
    entries: &[[u8; 32]],
) -> Result<(EntryPos, Stream), FsError> {
    let needed = entries.len() as u32;
    let mut stream = dir_stream;
    for _ in 0..INSERT_ATTEMPTS {
        if let Some(run) = dir::find_free_run(drive, &fs.layout, stream, needed)? {
            if run.tail.is_some() || !run.at_end {
                dir::write_set(drive, &run.slots, entries)?;
                return Ok((run.slots[0], stream));
            }
        }
        stream = extend_dir(fs, drive, stream)?;
        fs.set_node_stream(dir_node, stream);
        fs.refresh_dir_entry(drive, dir_node, stream)?;
    }
    Err(FsError::NoSpace)
}

pub fn write_file(
    fs: &ExFat,
    drive: &dyn BlockDevice,
    dir_node: NodeId,
    name: &str,
    data: &[u8],
) -> Result<(), FsError> {
    let node = fs.node(dir_node)?;
    if !node.is_dir {
        return Err(FsError::DirNotFound);
    }
    let name = name.trim();
    let units = entry::encode_name(name)?;
    let hash = fs.upcase.name_hash(&units);
    let size = cluster_size(fs);
    if size == 0 {
        return Err(FsError::Corrupt);
    }
    let needed = (data.len() as u64).div_ceil(size) as u32;
    let existing = dir::find_set(drive, &fs.layout, &fs.upcase, node.stream, name)?;
    if existing.as_ref().is_some_and(|set| set.is_dir()) {
        return Err(FsError::Exists);
    }
    let allocation = allocate(fs, drive, existing.as_ref(), needed)?;
    stream::write_clusters(drive, &fs.layout, &allocation.clusters, data)?;
    let no_fat_chain = finalize_chain(fs, drive, &allocation.clusters)?;
    let stream = Stream {
        first_cluster: allocation.clusters.first().copied().unwrap_or(0),
        data_len: data.len() as u64,
        valid_len: data.len() as u64,
        no_fat_chain,
    };
    if let Some(set) = existing.as_ref() {
        let mut raw = set.raw.clone();
        dir::refresh_stream(&mut raw, stream);
        dir::write_set(drive, &set.slots, &raw)?;
        fs.update_node_at(set.pos, stream);
        free_clusters(fs, drive, &allocation.excess)?;
        return Ok(());
    }
    let entries = dir::build_set(&units, hash, ATTR_ARCHIVE, stream);
    match insert_set(fs, drive, dir_node, node.stream, &entries) {
        Ok(_) => Ok(()),
        Err(err) => {
            free_clusters(fs, drive, &allocation.clusters)?;
            Err(err)
        }
    }
}

pub fn create_dir(
    fs: &ExFat,
    drive: &dyn BlockDevice,
    dir_node: NodeId,
    name: &str,
) -> Result<NodeId, FsError> {
    let node = fs.node(dir_node)?;
    if !node.is_dir {
        return Err(FsError::DirNotFound);
    }
    let name = name.trim();
    let units = entry::encode_name(name)?;
    let hash = fs.upcase.name_hash(&units);
    if dir::find_set(drive, &fs.layout, &fs.upcase, node.stream, name)?.is_some() {
        return Err(FsError::Exists);
    }
    let size = cluster_size(fs);
    let Some(mut extra) = fs
        .bitmap
        .allocate(drive, &fs.layout, 1, node.stream.first_cluster)?
    else {
        return Err(FsError::NoSpace);
    };
    let cluster = extra.remove(0);
    fs.layout.zero_cluster(drive, cluster)?;
    fat::write(drive, &fs.layout, cluster, FAT_EOC)?;
    let stream = Stream {
        first_cluster: cluster,
        data_len: size,
        valid_len: size,
        no_fat_chain: false,
    };
    let entries = dir::build_set(&units, hash, ATTR_DIRECTORY, stream);
    match insert_set(fs, drive, dir_node, node.stream, &entries) {
        Ok((pos, parent)) => {
            fs.add_node(Some((parent, pos)), stream, true)
        }
        Err(err) => {
            free_clusters(fs, drive, &[cluster])?;
            Err(err)
        }
    }
}

pub fn delete_file(
    fs: &ExFat,
    drive: &dyn BlockDevice,
    dir_node: NodeId,
    name: &str,
) -> Result<(), FsError> {
    let node = fs.node(dir_node)?;
    if !node.is_dir {
        return Err(FsError::DirNotFound);
    }
    let set = dir::find_set(drive, &fs.layout, &fs.upcase, node.stream, name.trim())?
        .ok_or(FsError::NotFound)?;
    if set.is_dir() {
        return Err(FsError::IsDir);
    }
    let clusters = stream_clusters(fs, drive, set.stream())?;
    let mut raw = set.raw.clone();
    for entry in raw.iter_mut() {
        entry[0] &= 0x7F;
    }
    dir::write_set(drive, &set.slots, &raw)?;
    free_clusters(fs, drive, &clusters)
}
