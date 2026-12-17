use mindos_common::budget::ChunkSize;
use mindos_common::progress as progress_kind;

use crate::{
    cancel, close, lseek, map_fill, mmap_file, munmap, open, progress, uptime_ms, yield_now, O_RDONLY,
};

const CHUNK_MIN: u64 = 64 * 1024;
const CHUNK_MAX: u64 = 4 * 1024 * 1024;
const CHUNK_TARGET_MS: u64 = 16;

pub const CANCELLED: i64 = -1000;

pub struct MappedFile {
    addr: u64,
    len: u64,
}

impl MappedFile {
    pub fn size(path: &str) -> Result<u64, i64> {
        let fd = open(path, O_RDONLY);
        if fd < 0 {
            return Err(fd);
        }
        let size = lseek(fd as u64, 0, 2);
        let _ = close(fd as u64);
        if size < 0 {
            Err(size)
        } else {
            Ok(size as u64)
        }
    }

    pub fn open(path: &str) -> Result<Self, i64> {
        if cancel() != 0 {
            return Err(CANCELLED);
        }
        let fd = open(path, O_RDONLY);
        if fd < 0 {
            return Err(fd);
        }
        let size = lseek(fd as u64, 0, 2);
        if size < 0 {
            let _ = close(fd as u64);
            return Err(size);
        }
        let len = size as u64;
        let mapped = mmap_file(fd as u64, 0, len);
        if mapped < 0 {
            let _ = close(fd as u64);
            return Err(mapped);
        }
        let addr = mapped as u64;
        let mut done = 0u64;
        let mut percent = 0u64;
        let mut chunk_size = ChunkSize::new(CHUNK_MIN as usize, CHUNK_MAX as usize);
        let _ = progress(0, len, progress_kind::LOAD);
        while done < len {
            if cancel() != 0 {
                let _ = munmap(addr, len);
                let _ = close(fd as u64);
                let _ = progress(0, 0, progress_kind::LOAD);
                return Err(CANCELLED);
            }
            let mark = uptime_ms();
            let chunk = (len - done).min(chunk_size.size() as u64);
            let filled = map_fill(fd as u64, done, addr + done, chunk);
            if filled <= 0 {
                let _ = munmap(addr, len);
                let _ = close(fd as u64);
                return Err(filled);
            }
            chunk_size.settle(uptime_ms().saturating_sub(mark), CHUNK_TARGET_MS);
            done += filled as u64;
            let next = if len > 0 { done.saturating_mul(100) / len } else { 100 };
            if next != percent {
                percent = next;
                let _ = progress(done, len, progress_kind::LOAD);
            }
            yield_now();
        }
        let _ = progress(0, 0, progress_kind::LOAD);
        let _ = close(fd as u64);
        Ok(Self { addr, len })
    }

    pub fn as_bytes(&self) -> &[u8] {
        unsafe { core::slice::from_raw_parts(self.addr as *const u8, self.len as usize) }
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Drop for MappedFile {
    fn drop(&mut self) {
        let _ = munmap(self.addr, self.len);
    }
}
