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
use crate::kernel::drivers::block::BlockDevice;

pub use detect::FsKind;
pub use error::{err_text, FsError};
pub use fat::FatFs;
pub use name::{eq_ignore_case, name_matches};
pub use partition::{PartitionInfo, PartitionKind};
pub use vfs::{BootVolume, VfsManager};

pub fn partition_label(drive: &dyn BlockDevice, part: &PartitionInfo) -> Option<String> {
    match part.fs {
        FsKind::Fat => fat::volume_label_at(drive, part.start_lba),
        FsKind::ExFat => exfat::volume_label_at(drive, part.start_lba),
        FsKind::Ntfs => ntfs::volume_label_at(drive, part.start_lba),
        FsKind::BitLocker | FsKind::Unknown => None,
    }
}

pub fn parse_drive_id(arg: &str) -> Option<u8> {
    let text = arg.trim();
    let bytes = text.as_bytes();
    if bytes.len() == 1 && bytes[0].is_ascii_alphabetic() {
        return Some(bytes[0].to_ascii_uppercase() - b'A');
    }
    text.parse::<u8>().ok()
}
