use alloc::string::String;

use super::abi::ENODEV;
use super::file;
use crate::kernel::fs::FsError;
use crate::kernel::sysinfo;

fn map(error: FsError) -> u64 {
    file::fs_errno(error)
}

pub fn getcwd() -> Option<String> {
    file::with_fs(|context| context.display())
}

pub fn chdir(path: &str) -> Result<(), u64> {
    let next = file::with_fs_vfs(|vfs, context| vfs.change_dir_in(context, path)).ok_or(ENODEV)?;
    let next = next.map_err(map)?;
    file::with_fs_mut(|context| *context = next).ok_or(ENODEV)?;
    Ok(())
}

pub fn mkdir(path: &str) -> Result<(), u64> {
    file::with_fs_vfs(|vfs, context| vfs.create_dir_in(context, path).map(|_| ()))
        .ok_or(ENODEV)?
        .map_err(map)
}

pub fn unlink(path: &str) -> Result<(), u64> {
    file::with_fs_vfs(|vfs, context| vfs.delete_file_in(context, path))
        .ok_or(ENODEV)?
        .map_err(map)
}

pub fn rmdir(path: &str) -> Result<(), u64> {
    file::with_fs_vfs(|vfs, context| vfs.delete_dir_in(context, path))
        .ok_or(ENODEV)?
        .map_err(map)
}

pub fn drive(id: u8, number: Option<u32>, buffer: &mut [u8]) -> Option<Option<usize>> {
    let mut next = None;
    let encoded = file::with_fs_vfs(|vfs, context| {
        sysinfo::drive_report_in(vfs, context, id, number, &mut next, buffer)
    })?;
    if let Some(context) = next {
        file::with_fs_mut(|current| *current = context)?;
    }
    Some(encoded)
}
