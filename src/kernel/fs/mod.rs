pub mod context;
pub mod detect;
pub mod entry;
pub mod error;
pub mod exfat;
pub mod fat;
mod fat_path;
pub mod name;
pub mod ntfs;
pub mod partition;
pub mod path;
pub mod unicode;
pub mod volume;
pub mod vfs;

use alloc::string::String;
use core::sync::atomic::{AtomicPtr, Ordering};
use crate::kernel::drivers::block::BlockDevice;

pub use context::{FileTarget, FsContext};
pub use detect::FsKind;
pub use error::{err_text, FsError};
pub use fat::FatFs;
pub use name::{eq_ignore_case, name_matches};
pub use partition::{PartitionInfo, PartitionKind};
pub use vfs::{BootVolume, OpenFile, OpenStream, VfsManager};

static SHARED: AtomicPtr<VfsManager> = AtomicPtr::new(core::ptr::null_mut());

pub fn install(vfs: &'static VfsManager) {
    SHARED.store(vfs as *const VfsManager as *mut VfsManager, Ordering::Release);
}

pub fn shared() -> Option<&'static VfsManager> {
    let pointer = SHARED.load(Ordering::Acquire);
    if pointer.is_null() {
        None
    } else {
        Some(unsafe { &*pointer })
    }
}

pub fn partition_label(drive: &dyn BlockDevice, part: &PartitionInfo) -> Option<String> {
    match part.fs {
        FsKind::Fat => fat::volume_label_at(drive, part.start_lba),
        FsKind::ExFat => exfat::volume_label_at(drive, part.start_lba),
        FsKind::Ntfs => ntfs::volume_label_at(drive, part.start_lba, part.sectors),
        FsKind::BitLocker | FsKind::Unknown => None,
    }
}

pub use mindos_common::command::parse_drive_id;
