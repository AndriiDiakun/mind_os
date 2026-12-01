use alloc::vec;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::FsError;
use super::stream;
use super::Layout;

const UPCASE_LIMIT: u64 = 128 * 1024;

pub struct UpCase {
    table: Vec<u16>,
}

impl UpCase {
    pub fn load(
        drive: &dyn BlockDevice,
        layout: &Layout,
        first_cluster: u32,
        data_len: u64,
    ) -> Result<Self, FsError> {
        let len = data_len.min(UPCASE_LIMIT);
        let mut bytes = vec![0u8; len as usize];
        stream::read_contiguous(drive, layout, first_cluster, 0, &mut bytes)?;
        let mut table = Vec::with_capacity(bytes.len() / 2);
        for pair in bytes.chunks_exact(2) {
            table.push(u16::from_le_bytes([pair[0], pair[1]]));
        }
        Ok(Self { table })
    }

    pub fn fallback() -> Self {
        Self { table: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.table.len()
    }

    pub fn unit(&self, unit: u16) -> u16 {
        match self.table.get(unit as usize) {
            Some(value) => *value,
            None if unit < 0x80 => (unit as u8).to_ascii_uppercase() as u16,
            None => unit,
        }
    }

    pub fn name_hash(&self, units: &[u16]) -> u16 {
        let mut hash = 0u16;
        for &unit in units {
            for byte in self.unit(unit).to_le_bytes() {
                hash = (hash >> 1) | ((hash & 1) << 15);
                hash = hash.wrapping_add(byte as u16);
            }
        }
        hash
    }

    pub fn eq(&self, left: &[u16], right: &[u16]) -> bool {
        left.len() == right.len()
            && left
                .iter()
                .zip(right.iter())
                .all(|(a, b)| self.unit(*a) == self.unit(*b))
    }
}
