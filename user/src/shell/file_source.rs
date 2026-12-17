use core::cell::Cell;

use mindlm_core::source::{SourceError, TensorSource};

use crate::{close, lseek, open, progress, read, O_RDONLY};

pub struct FileSource {
    fd: u64,
    len: u64,
}

impl FileSource {
    pub fn open(path: &str) -> Result<Self, i64> {
        let fd = open(path, O_RDONLY);
        if fd < 0 {
            return Err(fd);
        }
        let len = lseek(fd as u64, 0, 2);
        if len < 0 {
            let _ = close(fd as u64);
            return Err(len);
        }
        Ok(Self {
            fd: fd as u64,
            len: len as u64,
        })
    }
}

impl TensorSource for FileSource {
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
        if lseek(self.fd, offset as i64, 0) < 0 {
            return Err(SourceError::Io);
        }
        let mut done = 0usize;
        while done < buf.len() {
            let count = read(self.fd, &mut buf[done..]);
            if count <= 0 {
                return Err(SourceError::Io);
            }
            done += count as usize;
        }
        Ok(())
    }
}

impl Drop for FileSource {
    fn drop(&mut self) {
        let _ = close(self.fd);
    }
}

pub struct ProgressSource<S: TensorSource> {
    inner: S,
    kind: u64,
    total: u64,
    done: Cell<u64>,
}

impl<S: TensorSource> ProgressSource<S> {
    pub fn new(inner: S, kind: u64) -> Self {
        let total = inner.len();
        Self {
            inner,
            kind,
            total,
            done: Cell::new(0),
        }
    }
}

impl<S: TensorSource> TensorSource for ProgressSource<S> {
    fn len(&self) -> u64 {
        self.inner.len()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError> {
        self.inner.read_at(offset, buf)?;
        let reach = offset.saturating_add(buf.len() as u64);
        if reach > self.done.get() {
            self.done.set(reach);
        }
        let _ = progress(self.done.get(), self.total, self.kind);
        Ok(())
    }
}
