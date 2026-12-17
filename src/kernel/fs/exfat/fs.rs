use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::detect::FsKind;
use crate::kernel::fs::entry::{FsEntry, NodeId};
use crate::kernel::fs::unicode::utf16_to_string;
use crate::kernel::fs::volume::{FileReader, FileSystem, FileWriter};
use crate::kernel::fs::FsError;
use super::dir::{self, EntrySet};
use super::file::ExFatReader;
use super::write;
use super::writer::ExFatWriter;
use super::{ExFat, ROOT_NODE};

fn to_entry(set: &EntrySet, node: NodeId) -> FsEntry {
    FsEntry::new(
        utf16_to_string(&set.name),
        String::new(),
        set.is_dir(),
        if set.is_dir() { 0 } else { set.data_len },
        node,
    )
}

impl FileSystem for ExFat {
    fn kind(&self) -> FsKind {
        FsKind::ExFat
    }

    fn is_writable(&self) -> bool {
        true
    }

    fn root(&self) -> NodeId {
        ROOT_NODE
    }

    fn lookup(
        &self,
        drive: &dyn BlockDevice,
        dir: NodeId,
        name: &str,
    ) -> Result<FsEntry, FsError> {
        let node = self.node(dir)?;
        if !node.is_dir {
            return Err(FsError::DirNotFound);
        }
        let set = dir::find_set(drive, &self.layout, &self.upcase, node.stream, name)?
            .ok_or(FsError::NotFound)?;
        let id = self.add_node(
            Some((node.stream, set.pos)),
            set.stream(),
            set.is_dir(),
        )?;
        Ok(to_entry(&set, id))
    }

    fn read_dir(&self, drive: &dyn BlockDevice, dir: NodeId) -> Result<Vec<FsEntry>, FsError> {
        let node = self.node(dir)?;
        if !node.is_dir {
            return Err(FsError::DirNotFound);
        }
        let mut entries = Vec::new();
        dir::walk_sets(drive, &self.layout, node.stream, |set| {
            let id = self.add_node(
                Some((node.stream, set.pos)),
                set.stream(),
                set.is_dir(),
            )?;
            entries.push(to_entry(set, id));
            Ok(true)
        })?;
        Ok(entries)
    }

    fn open(
        &self,
        _drive: &dyn BlockDevice,
        entry: &FsEntry,
    ) -> Result<Box<dyn FileReader>, FsError> {
        let node = self.node(entry.node)?;
        if node.is_dir {
            return Err(FsError::DirNotFound);
        }
        Ok(Box::new(ExFatReader::new(
            self.layout,
            node.stream,
        )))
    }

    fn write_file(
        &self,
        drive: &dyn BlockDevice,
        dir: NodeId,
        name: &str,
        data: &[u8],
    ) -> Result<(), FsError> {
        write::write_file(self, drive, dir, name, data)
    }

    fn create_writer(
        &self,
        drive: &dyn BlockDevice,
        dir: NodeId,
        name: &str,
    ) -> Result<Box<dyn FileWriter>, FsError> {
        Ok(Box::new(ExFatWriter::create(self, drive, dir, name)?))
    }

    fn create_dir(
        &self,
        drive: &dyn BlockDevice,
        dir: NodeId,
        name: &str,
    ) -> Result<NodeId, FsError> {
        write::create_dir(self, drive, dir, name)
    }

    fn delete_file(
        &self,
        drive: &dyn BlockDevice,
        dir: NodeId,
        name: &str,
    ) -> Result<(), FsError> {
        write::delete_file(self, drive, dir, name)
    }

    fn delete_dir(
        &self,
        drive: &dyn BlockDevice,
        dir: NodeId,
        name: &str,
    ) -> Result<(), FsError> {
        write::delete_dir(self, drive, dir, name)
    }
}
