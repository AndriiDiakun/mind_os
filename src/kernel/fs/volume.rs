use alloc::boxed::Box;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::detect::FsKind;
use crate::kernel::fs::entry::{FsEntry, NodeId};
use crate::kernel::fs::FsError;

pub trait FileReader: Send {
    fn size(&self) -> u64;
    fn read(&mut self, drive: &dyn BlockDevice, buf: &mut [u8]) -> Result<usize, FsError>;
    #[allow(dead_code)]
    fn read_at(
        &mut self,
        drive: &dyn BlockDevice,
        offset: u64,
        buf: &mut [u8],
    ) -> Result<usize, FsError>;
}

pub trait FileWriter: Send {
    fn write(&mut self, drive: &dyn BlockDevice, buf: &[u8]) -> Result<usize, FsError>;
    fn reserve(&mut self, _drive: &dyn BlockDevice, _size: u64) -> Result<(), FsError> {
        Ok(())
    }
    fn finish(&mut self, drive: &dyn BlockDevice) -> Result<(), FsError>;
}

pub trait FileSystem: Send {
    fn kind(&self) -> FsKind;
    fn is_writable(&self) -> bool {
        false
    }
    fn root(&self) -> NodeId;
    fn lookup(
        &self,
        drive: &dyn BlockDevice,
        dir: NodeId,
        name: &str,
    ) -> Result<FsEntry, FsError>;
    fn read_dir(&self, drive: &dyn BlockDevice, dir: NodeId) -> Result<Vec<FsEntry>, FsError>;
    fn open(
        &self,
        drive: &dyn BlockDevice,
        entry: &FsEntry,
    ) -> Result<Box<dyn FileReader>, FsError>;
    fn write_file(
        &self,
        _drive: &dyn BlockDevice,
        _dir: NodeId,
        _name: &str,
        _data: &[u8],
    ) -> Result<(), FsError> {
        Err(FsError::ReadOnlyFs)
    }
    fn create_writer(
        &self,
        _drive: &dyn BlockDevice,
        _dir: NodeId,
        _name: &str,
    ) -> Result<Box<dyn FileWriter>, FsError> {
        Err(FsError::ReadOnlyFs)
    }
    fn create_dir(
        &self,
        _drive: &dyn BlockDevice,
        _dir: NodeId,
        _name: &str,
    ) -> Result<NodeId, FsError> {
        Err(FsError::ReadOnlyFs)
    }
    fn delete_file(
        &self,
        _drive: &dyn BlockDevice,
        _dir: NodeId,
        _name: &str,
    ) -> Result<(), FsError> {
        Err(FsError::ReadOnlyFs)
    }
    fn delete_dir(
        &self,
        _drive: &dyn BlockDevice,
        _dir: NodeId,
        _name: &str,
    ) -> Result<(), FsError> {
        Err(FsError::ReadOnlyFs)
    }
}
