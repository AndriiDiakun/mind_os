use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::gguf::GgufError;
use crate::source::TensorSource;

const BUFFER_BYTES: usize = 64 * 1024;

pub struct Cursor<'a, S: TensorSource + ?Sized> {
    source: &'a S,
    position: u64,
    buffer: Vec<u8>,
    buffer_start: u64,
    buffer_len: usize,
}

impl<'a, S: TensorSource + ?Sized> Cursor<'a, S> {
    pub fn new(source: &'a S) -> Self {
        Self {
            source,
            position: 0,
            buffer: Vec::new(),
            buffer_start: 0,
            buffer_len: 0,
        }
    }

    pub fn position(&self) -> u64 {
        self.position
    }

    pub fn remaining(&self) -> u64 {
        self.source.len().saturating_sub(self.position)
    }

    fn refill(&mut self) -> Result<(), GgufError> {
        let available = self.remaining();
        if available == 0 {
            return Err(GgufError::Truncated);
        }
        let want = if available >= BUFFER_BYTES as u64 {
            BUFFER_BYTES
        } else {
            available as usize
        };
        if self.buffer.len() < want {
            self.buffer.resize(want, 0);
        }
        self.source
            .read_at(self.position, &mut self.buffer[..want])
            .map_err(|_| GgufError::Source)?;
        self.buffer_start = self.position;
        self.buffer_len = want;
        Ok(())
    }

    pub fn take(&mut self, out: &mut [u8]) -> Result<(), GgufError> {
        let mut done = 0usize;
        while done < out.len() {
            let offset = self.position.wrapping_sub(self.buffer_start);
            let available = if offset < self.buffer_len as u64 {
                self.buffer_len - offset as usize
            } else {
                0
            };
            if available == 0 {
                self.refill()?;
                continue;
            }
            let count = available.min(out.len() - done);
            let start = offset as usize;
            out[done..done + count].copy_from_slice(&self.buffer[start..start + count]);
            self.position += count as u64;
            done += count;
        }
        Ok(())
    }

    pub fn skip(&mut self, count: u64) -> Result<(), GgufError> {
        if self.position.saturating_add(count) > self.source.len() {
            return Err(GgufError::Truncated);
        }
        self.position += count;
        Ok(())
    }

    pub fn seek(&mut self, position: u64) -> Result<(), GgufError> {
        if position > self.source.len() {
            return Err(GgufError::Truncated);
        }
        self.position = position;
        Ok(())
    }

    pub fn read_bytes<const N: usize>(&mut self) -> Result<[u8; N], GgufError> {
        let mut out = [0u8; N];
        self.take(&mut out)?;
        Ok(out)
    }

    pub fn read_u8(&mut self) -> Result<u8, GgufError> {
        Ok(self.read_bytes::<1>()?[0])
    }

    pub fn read_i8(&mut self) -> Result<i8, GgufError> {
        Ok(self.read_u8()? as i8)
    }

    pub fn read_bool(&mut self) -> Result<bool, GgufError> {
        Ok(self.read_u8()? != 0)
    }

    pub fn read_u16(&mut self) -> Result<u16, GgufError> {
        Ok(u16::from_le_bytes(self.read_bytes::<2>()?))
    }

    pub fn read_i16(&mut self) -> Result<i16, GgufError> {
        Ok(i16::from_le_bytes(self.read_bytes::<2>()?))
    }

    pub fn read_u32(&mut self) -> Result<u32, GgufError> {
        Ok(u32::from_le_bytes(self.read_bytes::<4>()?))
    }

    pub fn read_i32(&mut self) -> Result<i32, GgufError> {
        Ok(i32::from_le_bytes(self.read_bytes::<4>()?))
    }

    pub fn read_f32(&mut self) -> Result<f32, GgufError> {
        Ok(f32::from_le_bytes(self.read_bytes::<4>()?))
    }

    pub fn read_u64(&mut self) -> Result<u64, GgufError> {
        Ok(u64::from_le_bytes(self.read_bytes::<8>()?))
    }

    pub fn read_i64(&mut self) -> Result<i64, GgufError> {
        Ok(i64::from_le_bytes(self.read_bytes::<8>()?))
    }

    pub fn read_f64(&mut self) -> Result<f64, GgufError> {
        Ok(f64::from_le_bytes(self.read_bytes::<8>()?))
    }

    pub fn read_string(&mut self, limit: u64) -> Result<String, GgufError> {
        let length = self.read_u64()?;
        if length > limit {
            return Err(GgufError::StringTooLong(length));
        }
        if length > self.remaining() {
            return Err(GgufError::Truncated);
        }
        let mut bytes = vec![0u8; length as usize];
        self.take(&mut bytes)?;
        String::from_utf8(bytes).map_err(|_| GgufError::InvalidUtf8)
    }
}
