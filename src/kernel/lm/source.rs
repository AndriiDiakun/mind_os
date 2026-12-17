use alloc::boxed::Box;
use alloc::sync::Arc;
use core::cell::RefCell;

use mindlm_core::source::{SourceError, TensorSource};

use crate::kernel::drivers::block::SharedDevice;
use crate::kernel::fs::volume::FileReader;
use crate::kernel::fs::{FsError, VfsManager};

pub struct VfsSource {
    file: RefCell<Box<dyn FileReader>>,
    drive: Arc<SharedDevice>,
    len: u64,
}

impl VfsSource {
    pub fn open(vfs: &VfsManager, target: &str) -> Result<Self, FsError> {
        let (file, drive) = vfs.open_with_drive(target)?;
        let len = file.size();
        Ok(Self {
            file: RefCell::new(file),
            drive,
            len,
        })
    }
}

impl TensorSource for VfsSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError> {
        let end = offset
            .checked_add(buf.len() as u64)
            .ok_or(SourceError::OutOfBounds)?;
        if end > self.len {
            return Err(SourceError::OutOfBounds);
        }
        if buf.is_empty() {
            return Ok(());
        }
        let mut file = self.file.borrow_mut();
        let mut done = 0usize;
        while done < buf.len() {
            let position = offset + done as u64;
            let count = file
                .read_at(self.drive.as_ref(), position, &mut buf[done..])
                .map_err(|_| SourceError::Io)?;
            if count == 0 {
                return Err(SourceError::OutOfBounds);
            }
            done += count;
        }
        Ok(())
    }
}
