use alloc::boxed::Box;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::detect::FsKind;
use crate::kernel::fs::entry::{dir_node, file_node, node_cluster, FsEntry, NodeId};
use crate::kernel::fs::volume::{FileReader, FileSystem, FileWriter};
use crate::kernel::fs::{name_matches, FsError};
use super::read::FatReader;
use super::writer::FatWriter;
use super::{FatFile, FatFs};

impl FileSystem for FatFs {
    fn kind(&self) -> FsKind {
        FsKind::Fat
    }

    fn is_writable(&self) -> bool {
        true
    }

    fn root(&self) -> NodeId {
        dir_node(0)
    }

    fn lookup(
        &self,
        drive: &dyn BlockDevice,
        dir: NodeId,
        name: &str,
    ) -> Result<FsEntry, FsError> {
        let cluster = node_cluster(dir);
        let entries = self.entries_with_slots(drive, cluster)?;
        for entry in entries {
            if name_matches(&entry.file.name, name)
                || name_matches(&entry.file.short_name, name)
            {
                return Ok(fat_entry(&entry.file));
            }
        }
        Err(FsError::NotFound)
    }

    fn read_dir(&self, drive: &dyn BlockDevice, dir: NodeId) -> Result<Vec<FsEntry>, FsError> {
        let cluster = node_cluster(dir);
        Ok(self
            .entries_with_slots(drive, cluster)?
            .into_iter()
            .map(|entry| fat_entry(&entry.file))
            .collect())
    }

    fn open(
        &self,
        _drive: &dyn BlockDevice,
        entry: &FsEntry,
    ) -> Result<Box<dyn FileReader>, FsError> {
        let cluster = node_cluster(entry.node);
        let file = FatFile {
            name: entry.name.clone(),
            short_name: entry.short_name.clone(),
            is_dir: entry.is_dir,
            size: entry.size.min(u32::MAX as u64) as u32,
            first_cluster: cluster,
        };
        Ok(Box::new(FatReader::new(self.clone(), file)))
    }

    fn write_file(
        &self,
        drive: &dyn BlockDevice,
        dir: NodeId,
        name: &str,
        data: &[u8],
    ) -> Result<(), FsError> {
        FatFs::write_file(self, drive, node_cluster(dir), name, data)
    }

    fn create_writer(
        &self,
        drive: &dyn BlockDevice,
        dir: NodeId,
        name: &str,
    ) -> Result<Box<dyn FileWriter>, FsError> {
        Ok(Box::new(FatWriter::create(
            self.clone(),
            drive,
            node_cluster(dir),
            name,
        )?))
    }

    fn create_dir(
        &self,
        drive: &dyn BlockDevice,
        dir: NodeId,
        name: &str,
    ) -> Result<NodeId, FsError> {
        let cluster = FatFs::create_dir(self, drive, node_cluster(dir), name)?;
        Ok(dir_node(cluster))
    }

    fn delete_file(
        &self,
        drive: &dyn BlockDevice,
        dir: NodeId,
        name: &str,
    ) -> Result<(), FsError> {
        FatFs::delete_file(self, drive, node_cluster(dir), name)
    }

    fn delete_dir(
        &self,
        drive: &dyn BlockDevice,
        dir: NodeId,
        name: &str,
    ) -> Result<(), FsError> {
        FatFs::delete_dir(self, drive, node_cluster(dir), name)
    }
}

fn fat_entry(file: &FatFile) -> FsEntry {
    FsEntry::new(
        file.name.clone(),
        file.short_name.clone(),
        file.is_dir,
        file.size as u64,
        if file.is_dir {
            dir_node(file.first_cluster)
        } else {
            file_node(file.first_cluster)
        },
    )
}
