use alloc::vec;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::FsError;

#[derive(Clone, Copy, Debug)]
pub struct Run {
    pub vcn: u64,
    pub clusters: u64,
    pub lcn: Option<u64>,
}

pub fn parse(bytes: &[u8], lowest_vcn: u64) -> Result<Vec<Run>, FsError> {
    let mut runs = Vec::new();
    let mut pos = 0usize;
    let mut vcn = lowest_vcn;
    let mut lcn = 0i64;
    while pos < bytes.len() {
        let header = bytes[pos];
        pos += 1;
        if header == 0 {
            break;
        }
        let length_size = (header & 0x0F) as usize;
        let offset_size = (header >> 4) as usize;
        if length_size == 0 || length_size > 8 || offset_size > 8 {
            return Err(FsError::Corrupt);
        }
        if pos + length_size + offset_size > bytes.len() {
            return Err(FsError::Corrupt);
        }
        let clusters = read_unsigned(&bytes[pos..pos + length_size]);
        pos += length_size;
        if clusters == 0 {
            return Err(FsError::Corrupt);
        }
        let run_lcn = if offset_size == 0 {
            None
        } else {
            let delta = read_signed(&bytes[pos..pos + offset_size]);
            pos += offset_size;
            lcn = lcn.checked_add(delta).ok_or(FsError::Corrupt)?;
            if lcn < 0 {
                return Err(FsError::Corrupt);
            }
            Some(lcn as u64)
        };
        runs.push(Run {
            vcn,
            clusters,
            lcn: run_lcn,
        });
        vcn = vcn.checked_add(clusters).ok_or(FsError::Corrupt)?;
    }
    Ok(runs)
}

fn read_unsigned(bytes: &[u8]) -> u64 {
    let mut value = 0u64;
    for (index, byte) in bytes.iter().enumerate() {
        value |= (*byte as u64) << (index * 8);
    }
    value
}

fn read_signed(bytes: &[u8]) -> i64 {
    let value = read_unsigned(bytes);
    let bits = bytes.len() * 8;
    if bits < 64 && value & (1u64 << (bits - 1)) != 0 {
        (value as i64) - (1i64 << bits)
    } else {
        value as i64
    }
}

pub fn read_at(
    drive: &dyn BlockDevice,
    part_start: u32,
    cluster_size: u32,
    runs: &[Run],
    offset: u64,
    limit: u64,
    buf: &mut [u8],
) -> Result<usize, FsError> {
    if offset >= limit || buf.is_empty() {
        return Ok(0);
    }
    let end = offset.saturating_add(buf.len() as u64).min(limit);
    let cluster_size = cluster_size as u64;
    let mut pos = offset;
    let mut done = 0usize;
    while pos < end {
        let vcn = pos / cluster_size;
        let within = pos % cluster_size;
        let run = runs
            .iter()
            .find(|run| vcn >= run.vcn && vcn < run.vcn + run.clusters)
            .ok_or(FsError::Corrupt)?;
        let run_clusters = run.clusters - (vcn - run.vcn);
        let run_bytes = run_clusters * cluster_size - within;
        let take = (end - pos).min(run_bytes) as usize;
        let dest = &mut buf[done..done + take];
        match run.lcn {
            Some(lcn) => {
                let byte_offset = (lcn + (vcn - run.vcn)) * cluster_size + within;
                let absolute = part_start as u64 * 512 + byte_offset;
                let sector = absolute / 512;
                let skip = (absolute % 512) as usize;
                let sectors = (skip + take).div_ceil(512) as u32;
                if sector + sectors as u64 > u32::MAX as u64 {
                    return Err(FsError::UnsupportedFeature);
                }
                let mut tmp = vec![0u8; sectors as usize * 512];
                drive.read_sectors(sector as u32, sectors, &mut tmp)?;
                dest.copy_from_slice(&tmp[skip..skip + take]);
            }
            None => dest.fill(0),
        }
        pos += take as u64;
        done += take;
    }
    Ok(done)
}
