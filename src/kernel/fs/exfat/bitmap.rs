use alloc::vec;
use alloc::vec::Vec;

use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::FsError;
use super::stream;
use super::Layout;

const SCAN_BYTES: u64 = 1024;
const SPAN_BYTES: u64 = 4096;

#[derive(Clone, Copy, Debug)]
pub struct Bitmap {
    first_cluster: u32,
    data_len: u64,
}

impl Bitmap {
    pub fn new(first_cluster: u32, data_len: u64) -> Result<Self, FsError> {
        if first_cluster < 2 || data_len == 0 {
            return Err(FsError::Corrupt);
        }
        Ok(Self {
            first_cluster,
            data_len,
        })
    }

    pub fn read(
        &self,
        drive: &dyn BlockDevice,
        layout: &Layout,
        offset: u64,
        buf: &mut [u8],
    ) -> Result<(), FsError> {
        if offset
            .checked_add(buf.len() as u64)
            .map_or(true, |end| end > self.data_len)
        {
            return Err(FsError::Corrupt);
        }
        stream::read_contiguous(drive, layout, self.first_cluster, offset, buf)
    }

    fn write(
        &self,
        drive: &dyn BlockDevice,
        layout: &Layout,
        offset: u64,
        buf: &[u8],
    ) -> Result<(), FsError> {
        if offset
            .checked_add(buf.len() as u64)
            .map_or(true, |end| end > self.data_len)
        {
            return Err(FsError::Corrupt);
        }
        stream::write_contiguous(drive, layout, self.first_cluster, offset, buf)
    }

    fn scan<F>(
        &self,
        drive: &dyn BlockDevice,
        layout: &Layout,
        start: u32,
        end: u32,
        mut visit: F,
    ) -> Result<(), FsError>
    where
        F: FnMut(u32, bool),
    {
        if start >= end {
            return Ok(());
        }
        let first_byte = (start - 2) as u64 / 8;
        let last_byte = ((end - 2) as u64 / 8).min(self.data_len.saturating_sub(1));
        let mut buf = vec![0u8; SCAN_BYTES as usize];
        let mut byte = first_byte;
        while byte <= last_byte {
            let available = self.data_len - byte;
            let count = ((last_byte - byte + 1).min(SCAN_BYTES).min(available)) as usize;
            if count == 0 {
                break;
            }
            self.read(drive, layout, byte, &mut buf[..count])?;
            let from = ((start - 2) as u64).max(byte * 8);
            let to = ((end - 2) as u64).min((byte + count as u64) * 8);
            for bit in from..to {
                let value = buf[(bit / 8 - byte) as usize] & (1 << (bit % 8)) != 0;
                visit(bit as u32 + 2, value);
            }
            byte += count as u64;
        }
        Ok(())
    }

    fn update_bits(
        &self,
        drive: &dyn BlockDevice,
        layout: &Layout,
        first: u32,
        end: u32,
        allocated: bool,
    ) -> Result<(), FsError> {
        if first >= end {
            return Ok(());
        }
        let first_byte = (first - 2) as u64 / 8;
        let last_byte = ((end - 3) as u64 / 8).min(self.data_len.saturating_sub(1));
        let mut buf = vec![0u8; (last_byte - first_byte + 1) as usize];
        self.read(drive, layout, first_byte, &mut buf)?;
        for cluster in first..end {
            let bit = (cluster - 2) as u64;
            let byte = (bit / 8 - first_byte) as usize;
            let mask = 1u8 << (bit % 8);
            if allocated {
                buf[byte] |= mask;
            } else {
                buf[byte] &= !mask;
            }
        }
        self.write(drive, layout, first_byte, &buf)
    }

    fn set_many(
        &self,
        drive: &dyn BlockDevice,
        layout: &Layout,
        clusters: &[u32],
        allocated: bool,
    ) -> Result<(), FsError> {
        let mut sorted = clusters.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted.iter().any(|cluster| !layout.valid_cluster(*cluster)) {
            return Err(FsError::Corrupt);
        }
        let mut index = 0usize;
        while index < sorted.len() {
            let first_byte = (sorted[index] - 2) as u64 / 8;
            let mut end = index + 1;
            while end < sorted.len() {
                let byte = (sorted[end] - 2) as u64 / 8;
                if byte >= first_byte + SPAN_BYTES {
                    break;
                }
                end += 1;
            }
            let last_byte = (sorted[end - 1] - 2) as u64 / 8;
            let size = (last_byte - first_byte + 1) as usize;
            let mut buf = Vec::new();
            buf.try_reserve_exact(size).map_err(|_| FsError::NoSpace)?;
            buf.resize(size, 0);
            self.read(drive, layout, first_byte, &mut buf)?;
            for &cluster in &sorted[index..end] {
                let bit = (cluster - 2) as u64;
                let byte = (bit / 8 - first_byte) as usize;
                let mask = 1u8 << (bit % 8);
                if allocated {
                    buf[byte] |= mask;
                } else {
                    buf[byte] &= !mask;
                }
            }
            self.write(drive, layout, first_byte, &buf)?;
            index = end;
        }
        Ok(())
    }

    pub fn allocate(
        &self,
        drive: &dyn BlockDevice,
        layout: &Layout,
        needed: u32,
        hint: u32,
    ) -> Result<Option<Vec<u32>>, FsError> {
        if needed == 0 {
            return Ok(Some(Vec::new()));
        }
        if needed > layout.cluster_count {
            return Ok(None);
        }
        let start = hint.saturating_sub(2).min(layout.cluster_count);
        let mut singles: Vec<u32> = Vec::new();
        let mut run_start = 0u32;
        let mut contiguous = None;
        for (range_start, range_end) in [(start, layout.cluster_count), (0, start)] {
            if range_start >= range_end {
                continue;
            }
            let mut run_len = 0u32;
            self.scan(drive, layout, range_start + 2, range_end + 2, |cluster, used| {
                if used || contiguous.is_some() {
                    run_len = 0;
                    return;
                }
                if run_len == 0 {
                    run_start = cluster;
                }
                run_len += 1;
                if run_len >= needed {
                    contiguous = Some(run_start);
                    return;
                }
                if singles.len() < needed as usize {
                    singles.push(cluster);
                }
            })?;
            if contiguous.is_some() {
                break;
            }
        }
        if let Some(first) = contiguous {
            self.update_bits(drive, layout, first, first + needed, true)?;
            let mut clusters = Vec::with_capacity(needed as usize);
            for cluster in first..first + needed {
                clusters.push(cluster);
            }
            return Ok(Some(clusters));
        }
        if singles.len() == needed as usize {
            self.set_many(drive, layout, &singles, true)?;
            return Ok(Some(singles));
        }
        Ok(None)
    }

    pub fn free_many(
        &self,
        drive: &dyn BlockDevice,
        layout: &Layout,
        clusters: &[u32],
    ) -> Result<(), FsError> {
        self.set_many(drive, layout, clusters, false)
    }
}
