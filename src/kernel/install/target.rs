use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::partition::{scan_partitions, PartitionInfo, PartitionKind};
use crate::kernel::fs::VfsManager;

#[derive(Clone, Copy)]
pub struct Candidate {
    pub drive_index: usize,
    pub drive_id: u8,
    pub partition: PartitionInfo,
}

fn best_partition(drive: &dyn BlockDevice) -> Option<PartitionInfo> {
    scan_partitions(drive)
        .into_iter()
        .filter(|part| part.is_fat() && part.start_lba > 0)
        .min_by_key(|part| match part.kind {
            PartitionKind::Esp => 0,
            PartitionKind::Fat => 1,
            PartitionKind::BasicData => 2,
            PartitionKind::Recovery | PartitionKind::Msr | PartitionKind::Other => 3,
        })
}

pub fn candidates(vfs: &VfsManager) -> Vec<Candidate> {
    let mut out = Vec::new();
    for (index, drive) in vfs.drives().iter().enumerate() {
        if !drive.is_online() {
            continue;
        }
        if let Some(partition) = best_partition(drive.as_ref()) {
            out.push(Candidate {
                drive_index: index,
                drive_id: drive.id(),
                partition,
            });
        }
    }
    out
}

pub fn find(vfs: &VfsManager, drive_id: u8) -> Option<Candidate> {
    let index = vfs.drives().iter().position(|drive| drive.id() == drive_id)?;
    let drive = vfs.drives().get(index)?;
    if !drive.is_online() {
        return None;
    }
    let partition = best_partition(drive.as_ref())?;
    Some(Candidate {
        drive_index: index,
        drive_id,
        partition,
    })
}

fn has_whole_disk_fat(drive: &dyn BlockDevice) -> bool {
    scan_partitions(drive)
        .into_iter()
        .any(|part| part.start_lba == 0 && part.is_fat())
}

pub fn whole_disk(vfs: &VfsManager, drive_id: u8) -> bool {
    let Some(index) = vfs.drives().iter().position(|drive| drive.id() == drive_id) else {
        return false;
    };
    let Some(drive) = vfs.drives().get(index) else {
        return false;
    };
    drive.is_online() && has_whole_disk_fat(drive.as_ref())
}

pub fn whole_disk_ids(vfs: &VfsManager) -> Vec<u8> {
    let mut out = Vec::new();
    for drive in vfs.drives() {
        if drive.is_online() && has_whole_disk_fat(drive.as_ref()) {
            out.push(drive.id());
        }
    }
    out
}
