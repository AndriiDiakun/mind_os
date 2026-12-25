#![allow(dead_code)]

use alloc::format;
use alloc::vec::Vec;

use super::config;
use super::space;
use crate::kernel::fs::{err_text, FsContext, FsError, VfsManager};

#[derive(Clone, Copy)]
pub enum ImageError {
    Fs(FsError),
    Empty,
    TooLarge,
}

impl ImageError {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fs(error) => err_text(error),
            Self::Empty => "program image is empty",
            Self::TooLarge => "program image is too large",
        }
    }
}

pub fn load(vfs: &VfsManager, context: &FsContext, path: &str) -> Result<Vec<u8>, ImageError> {
    if is_plain_name(path) {
        if let Some(boot) = vfs.boot_context() {
            let apps_path = format!("{}\\{}", config::APPS_DIR, path);
            if let Ok(bytes) = read_file(vfs, &boot, &apps_path) {
                return Ok(bytes);
            }
        }
    }
    let mut error = match read_file(vfs, context, path) {
        Ok(bytes) => return Ok(bytes),
        Err(error) => error,
    };
    if !has_drive(path) {
        if let Some(boot) = vfs.boot_context() {
            match read_file(vfs, &boot, path) {
                Ok(bytes) => return Ok(bytes),
                Err(from_boot) => error = from_boot,
            }
        }
    }
    if path.eq_ignore_ascii_case(config::PROGRAM_PATH) {
        return Ok(space::EMBEDDED_PROGRAM.to_vec());
    }
    Err(error)
}

fn is_plain_name(path: &str) -> bool {
    !path.is_empty() && !path.contains('\\') && !path.contains('/') && !has_drive(path)
}

fn has_drive(path: &str) -> bool {
    path.len() >= 2 && path.as_bytes()[1] == b':'
}

fn read_file(
    vfs: &VfsManager,
    context: &FsContext,
    path: &str,
) -> Result<Vec<u8>, ImageError> {
    let (mut reader, drive) = vfs
        .open_with_drive_in(context, path)
        .map_err(ImageError::Fs)?;
    let size = reader.size();
    if size == 0 {
        return Err(ImageError::Empty);
    }
    if size > config::PROGRAM_SIZE_LIMIT {
        return Err(ImageError::TooLarge);
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size as usize)
        .map_err(|_| ImageError::Fs(FsError::NoSpace))?;
    bytes.resize(size as usize, 0);
    let mut filled = 0usize;
    while filled < bytes.len() {
        let read = reader
            .read(drive.as_ref(), &mut bytes[filled..])
            .map_err(ImageError::Fs)?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    bytes.truncate(filled);
    if bytes.is_empty() {
        return Err(ImageError::Empty);
    }
    Ok(bytes)
}
