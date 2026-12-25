use alloc::vec;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::FsError;
use super::attr;
use super::boot::Boot;
use super::record;
use super::runlist::{self, Run};

pub struct Mft {
    pub record_size: u32,
    pub cluster_size: u32,
    pub data_size: u64,
    part_total: u32,
    runs: Vec<Run>,
    resident: Option<Vec<u8>>,
}

impl Mft {
    pub fn open(
        drive: &dyn BlockDevice,
        part_start: u32,
        part_total: u32,
        boot: &Boot,
    ) -> Result<Self, FsError> {
        if boot.mft_record_size % 512 != 0 || part_total == 0 {
            return Err(FsError::UnsupportedFeature);
        }
        let partition_end = (part_start as u64)
            .checked_add(part_total as u64)
            .ok_or(FsError::Corrupt)?;
        let byte_offset = boot
            .mft_lcn
            .checked_mul(boot.cluster_size as u64)
            .ok_or(FsError::Corrupt)?;
        let absolute = (part_start as u64)
            .checked_mul(512)
            .and_then(|bytes| bytes.checked_add(byte_offset))
            .ok_or(FsError::Corrupt)?;
        if absolute % 512 != 0 {
            return Err(FsError::Corrupt);
        }
        let sector = absolute / 512;
        let count = boot.mft_record_size / 512;
        let Some(end_sector) = sector.checked_add(count as u64) else {
            return Err(FsError::UnsupportedFeature);
        };
        if end_sector > partition_end {
            return Err(FsError::Corrupt);
        }
        if end_sector > u32::MAX as u64 {
            return Err(FsError::UnsupportedFeature);
        }
        let mut raw = vec![0u8; boot.mft_record_size as usize];
        drive.read_sectors(sector as u32, count, &mut raw)?;
        let record = record::parse(&mut raw, boot.bytes_per_sector)?;
        let data = attr::data(&record).ok_or(FsError::Corrupt)?;
        if let Some(non_resident) = &data.non_resident {
            Ok(Self {
                record_size: boot.mft_record_size,
                cluster_size: boot.cluster_size,
                data_size: non_resident.data_size,
                part_total,
                runs: non_resident.runs.clone(),
                resident: None,
            })
        } else if let Some(value) = &data.resident {
            Ok(Self {
                record_size: boot.mft_record_size,
                cluster_size: boot.cluster_size,
                data_size: value.len() as u64,
                part_total,
                runs: Vec::new(),
                resident: Some(value.clone()),
            })
        } else {
            Err(FsError::Corrupt)
        }
    }

    pub fn read_record(
        &self,
        drive: &dyn BlockDevice,
        part_start: u32,
        number: u64,
    ) -> Result<Vec<u8>, FsError> {
        let offset = number
            .checked_mul(self.record_size as u64)
            .ok_or(FsError::Corrupt)?;
        if offset >= self.data_size {
            return Err(FsError::NotFound);
        }
        let mut buf = vec![0u8; self.record_size as usize];
        if let Some(resident) = &self.resident {
            let end = offset
                .checked_add(buf.len() as u64)
                .ok_or(FsError::Corrupt)?;
            if end > resident.len() as u64 {
                return Err(FsError::Corrupt);
            }
            buf.copy_from_slice(&resident[offset as usize..end as usize]);
        } else {
            let got = runlist::read_at(
                drive,
                part_start,
                self.part_total,
                self.cluster_size,
                &self.runs,
                offset,
                self.data_size,
                &mut buf,
            )?;
            if got < buf.len() {
                return Err(FsError::Corrupt);
            }
        }
        Ok(buf)
    }
}
