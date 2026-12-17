use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::entry::NodeId;
use crate::kernel::fs::FsError;
use super::clusters::{
    allocate, cluster_size, extend_dir, finalize_chain, free_clusters, stream_clusters,
};
use super::dir::{self, EntryPos};
use super::entry::{self, ATTR_ARCHIVE, ATTR_DIRECTORY};
use super::fat::{self, FAT_EOC};
use super::stream::{self, Stream};
use super::ExFat;

const INSERT_ATTEMPTS: usize = 4;

pub(crate) fn insert_set(
    fs: &ExFat,
    drive: &dyn BlockDevice,
    dir_node: NodeId,
    dir_stream: Stream,
    entries: &[[u8; 32]],
) -> Result<(Vec<EntryPos>, Stream), FsError> {
    let needed = entries.len() as u32;
    let mut stream = dir_stream;
    for _ in 0..INSERT_ATTEMPTS {
        if let Some(run) = dir::find_free_run(drive, &fs.layout, stream, needed)? {
            if run.tail.is_some() || !run.at_end {
                dir::write_set(drive, &run.slots, entries)?;
                return Ok((run.slots, stream));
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
    let size = cluster_size(&fs.layout);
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
        drive.sync();
        return Ok(());
    }
    let entries = dir::build_set(&units, hash, ATTR_ARCHIVE, stream);
    match insert_set(fs, drive, dir_node, node.stream, &entries) {
        Ok(_) => {
            drive.sync();
            Ok(())
        }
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
    let size = cluster_size(&fs.layout);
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
        Ok((slots, parent)) => {
            let pos = *slots.first().ok_or(FsError::NoSpace)?;
            fs.add_node(Some((parent, pos)), stream, true)
        }
        Err(err) => {
            free_clusters(fs, drive, &[cluster])?;
            Err(err)
        }
    }
}

pub fn delete_dir(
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
    if !set.is_dir() {
        return Err(FsError::NotDir);
    }
    let mut has_entries = false;
    dir::walk_sets(drive, &fs.layout, set.stream(), |_| {
        has_entries = true;
        Ok(false)
    })?;
    if has_entries {
        return Err(FsError::DirNotEmpty);
    }
    let clusters = stream_clusters(fs, drive, set.stream())?;
    let mut raw = set.raw.clone();
    for entry in raw.iter_mut() {
        entry[0] &= 0x7F;
    }
    dir::write_set(drive, &set.slots, &raw)?;
    fs.forget_node(set.pos);
    free_clusters(fs, drive, &clusters)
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
