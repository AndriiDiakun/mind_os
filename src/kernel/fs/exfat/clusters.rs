use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::FsError;
use super::dir::EntrySet;
use super::fat::{self, FAT_EOC};
use super::layout::Layout;
use super::stream::Stream;
use super::ExFat;

const MAX_DIR_BYTES: u64 = 256 * 1024 * 1024;
pub(crate) const MAX_STREAM_CLUSTERS: u64 = 262_144;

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
    if !fs.layout.valid_cluster(stream.first_cluster) {
        return Err(FsError::Corrupt);
    }
    let cluster_size = cluster_size(&fs.layout);
    if cluster_size == 0 {
        return Err(FsError::Corrupt);
    }
    let capacity_clusters = fs.layout.cluster_count as u64;
    let count = if stream.data_len == u64::MAX {
        MAX_DIR_BYTES
            .div_ceil(cluster_size)
            .min(capacity_clusters)
            .min(MAX_STREAM_CLUSTERS)
    } else {
        let requested = stream.data_len.div_ceil(cluster_size);
        if requested > capacity_clusters {
            return Err(FsError::Corrupt);
        }
        if requested > MAX_STREAM_CLUSTERS {
            return Err(FsError::UnsupportedFeature);
        }
        requested
    };
    if count == 0 {
        return Ok(Vec::new());
    }
    if stream.no_fat_chain {
        let last = (stream.first_cluster as u64)
            .checked_add(count - 1)
            .ok_or(FsError::Corrupt)?;
        if last > fs.layout.last_cluster() as u64 {
            return Err(FsError::Corrupt);
        }
        let amount = usize::try_from(count).map_err(|_| FsError::Corrupt)?;
        let mut clusters = Vec::new();
        clusters
            .try_reserve_exact(amount)
            .map_err(|_| FsError::NoSpace)?;
        for index in 0..count {
            clusters.push(stream.first_cluster + index as u32);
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
    let contiguous = clusters
        .windows(2)
        .all(|pair| pair[0].checked_add(1) == Some(pair[1]));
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
    if stream.data_len != u64::MAX {
        let data_len = stream.data_len.checked_add(size).ok_or(FsError::Corrupt)?;
        if data_len > MAX_DIR_BYTES || data_len > fs.layout.capacity_bytes() {
            return Err(FsError::NoSpace);
        }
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
    let contiguous = stream.no_fat_chain && cluster == last.checked_add(1).ok_or(FsError::Corrupt)?;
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
        stream.data_len.checked_add(size).ok_or(FsError::Corrupt)?
    };
    Ok(Stream {
        first_cluster: stream.first_cluster,
        data_len,
        valid_len: data_len,
        no_fat_chain: contiguous,
    })
}
