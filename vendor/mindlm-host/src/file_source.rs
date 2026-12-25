use std::fs::File;
use std::io;
use std::path::Path;

use mindlm_core::source::{SourceError, TensorSource};

pub struct FileSource {
    file: File,
    len: u64,
}

impl FileSource {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self { file, len })
    }
}

impl TensorSource for FileSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError> {
        let mut done = 0usize;
        while done < buf.len() {
            let position = offset
                .checked_add(done as u64)
                .ok_or(SourceError::OutOfBounds)?;
            let count = read_at_position(&self.file, position, &mut buf[done..])
                .map_err(|_| SourceError::Io)?;
            if count == 0 {
                return Err(SourceError::OutOfBounds);
            }
            done += count;
        }
        Ok(())
    }
}

#[cfg(windows)]
fn read_at_position(file: &File, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    use std::os::windows::fs::FileExt;
    file.seek_read(buf, offset)
}

#[cfg(unix)]
fn read_at_position(file: &File, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    use std::os::unix::fs::FileExt;
    file.read_at(buf, offset)
}
