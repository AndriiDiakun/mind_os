use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::FsError;
use super::dir::EntrySet;
use super::fat::{self, FAT_EOC};
use super::layout::Layout;
use super::stream::Stream;
use super::ExFat;

const MAX_DIR_BYTES: u64 = 256 * 1024 * 1024;

pub(crate) struct Allocation {
    pub clusters: Vec<u32>,
    pub excess: Vec<u32>,
}

pub(crate) fn cluster_size(layout: &Layout) -> u64 {
    layout.cluster_size as u64
}

pub(crate) fn stream_clusters(
    fs: &ExFat,
    drive: &dyn BlockDevice,
    stream: Stream,
) -> Result<Vec<u32>, FsError> {
    if stream.first_cluster < 2 || stream.data_len == 0 {
        return Ok(Vec::new());
    }
    let count = if stream.data_len == u64::MAX {
        MAX_DIR_BYTES.div_ceil(cluster_size(&fs.layout)).max(1)
    } else {
        stream.data_len.div_ceil(cluster_size(&fs.layout))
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
    if stream.data_len != u64::MAX && (clusters.len() as u64) < count {
        return Err(FsError::Corrupt);
    }
    clusters.truncate(count as usize);
    Ok(clusters)
}

pub(crate) fn allocate(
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

pub(crate) fn finalize_chain(
    fs: &ExFat,
    drive: &dyn BlockDevice,
    clusters: &[u32],
) -> Result<bool, FsError> {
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

pub(crate) fn free_clusters(
    fs: &ExFat,
    drive: &dyn BlockDevice,
    clusters: &[u32],
) -> Result<(), FsError> {
    if clusters.is_empty() {
        return Ok(());
    }
    fs.bitmap.free_many(drive, &fs.layout, clusters)
}

pub(crate) fn extend_dir(
    fs: &ExFat,
    drive: &dyn BlockDevice,
    stream: Stream,
) -> Result<Stream, FsError> {
    let size = cluster_size(&fs.layout);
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
