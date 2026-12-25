use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, Ordering};

use super::abi::{
    self, access_mode, DIRENT_DIR, DIRENT_FILE, EACCES, EBADF, EBUSY, EEXIST, EFBIG, EINVAL, EIO,
    EISDIR, EMFILE, ENODEV, ENOENT, ENOSPC, ENOTDIR, ENOTEMPTY, EROFS, O_CREAT, O_RDONLY, O_RDWR,
    O_STREAM, O_TRUNC, O_WRONLY,
};
use super::config;
use super::file_buffer;
use crate::kernel::cpu::{self, MAX_CPUS};
use crate::kernel::fs::entry::FsEntry;
use crate::kernel::fs::{FileTarget, FsContext, FsError, OpenFile, OpenStream, VfsManager};

const FIRST_FD: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Read,
    Write,
    ReadWrite,
}

impl Access {
    const fn readable(self) -> bool {
        matches!(self, Self::Read | Self::ReadWrite)
    }

    const fn writable(self) -> bool {
        matches!(self, Self::Write | Self::ReadWrite)
    }
}

enum EntryKind {
    File {
        target: FileTarget,
        reader: Option<OpenFile>,
        data: Vec<u8>,
        offset: usize,
    },
    Stream(OpenStream),
    Dir {
        entries: Vec<FsEntry>,
        index: usize,
    },
}

struct Entry {
    access: Access,
    kind: EntryKind,
    dirty: bool,
}

struct Backing {
    target: FileTarget,
    reader: Option<OpenFile>,
    data: Vec<u8>,
    created: bool,
}

pub struct FileTable {
    entries: Vec<Option<Entry>>,
}

impl FileTable {
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    fn insert(&mut self, entry: Entry) -> Result<u64, u64> {
        let index = match self.entries.iter().position(Option::is_none) {
            Some(index) => index,
            None => {
                if self.entries.len() >= config::FD_LIMIT {
                    return Err(EMFILE);
                }
                self.entries.push(None);
                self.entries.len() - 1
            }
        };
        self.entries[index] = Some(entry);
        Ok((index + FIRST_FD) as u64)
    }

    fn entry(&mut self, fd: u64) -> Result<&mut Entry, u64> {
        self.entries
            .get_mut(index_of(fd)?)
            .and_then(Option::as_mut)
            .ok_or(EBADF)
    }

    fn take(&mut self, fd: u64) -> Result<Entry, u64> {
        self.entries
            .get_mut(index_of(fd)?)
            .and_then(Option::take)
            .ok_or(EBADF)
    }

    fn used_buffer(&self) -> usize {
        self.entries.iter().flatten().fold(0usize, |total, entry| {
            let bytes = match &entry.kind {
                EntryKind::File { data, .. } => data.len(),
                _ => 0,
            };
            total.saturating_add(bytes)
        })
    }

    fn available_buffer(&self) -> usize {
        config::OPEN_BUFFER_BUDGET.saturating_sub(self.used_buffer())
    }
}

static TABLE: [AtomicPtr<FileTable>; MAX_CPUS] =
    [const { AtomicPtr::new(core::ptr::null_mut()) }; MAX_CPUS];
static VFS: [AtomicPtr<VfsManager>; MAX_CPUS] =
    [const { AtomicPtr::new(core::ptr::null_mut()) }; MAX_CPUS];
static FS: [AtomicPtr<FsContext>; MAX_CPUS] =
    [const { AtomicPtr::new(core::ptr::null_mut()) }; MAX_CPUS];

pub struct Guard {
    index: usize,
    previous_table: *mut FileTable,
    previous_vfs: *mut VfsManager,
}

pub struct FsGuard {
    index: usize,
    previous: *mut FsContext,
}

pub fn bind(table: &mut FileTable, vfs: Option<&VfsManager>) -> Guard {
    let index = cpu::current();
    let previous_table = TABLE[index].swap(table as *mut FileTable, Ordering::AcqRel);
    let previous_vfs = match vfs {
        Some(vfs) => VFS[index].swap(vfs as *const VfsManager as *mut VfsManager, Ordering::AcqRel),
        None => VFS[index].swap(core::ptr::null_mut(), Ordering::AcqRel),
    };
    Guard {
        index,
        previous_table,
        previous_vfs,
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        VFS[self.index].store(self.previous_vfs, Ordering::Release);
        TABLE[self.index].store(self.previous_table, Ordering::Release);
    }
}

pub fn bind_fs(context: &mut FsContext) -> FsGuard {
    let index = cpu::current();
    let previous = FS[index].swap(context as *mut FsContext, Ordering::AcqRel);
    FsGuard { index, previous }
}

impl Drop for FsGuard {
    fn drop(&mut self) {
        FS[self.index].store(self.previous, Ordering::Release);
    }
}

fn with_table<R>(f: impl FnOnce(&mut FileTable) -> R) -> Option<R> {
    let pointer = TABLE[cpu::current()].load(Ordering::Acquire);
    if pointer.is_null() {
        return None;
    }
    Some(unsafe { f(&mut *pointer) })
}

pub(super) fn with_vfs<R>(f: impl FnOnce(&VfsManager) -> R) -> Option<R> {
    let pointer = VFS[cpu::current()].load(Ordering::Acquire);
    if pointer.is_null() {
        return None;
    }
    Some(unsafe { f(&*pointer) })
}

pub(super) fn with_fs<R>(f: impl FnOnce(&FsContext) -> R) -> Option<R> {
    let pointer = FS[cpu::current()].load(Ordering::Acquire);
    if pointer.is_null() {
        return None;
    }
    Some(unsafe { f(&*pointer) })
}

pub(super) fn with_fs_mut<R>(f: impl FnOnce(&mut FsContext) -> R) -> Option<R> {
    let pointer = FS[cpu::current()].load(Ordering::Acquire);
    if pointer.is_null() {
        return None;
    }
    Some(unsafe { f(&mut *pointer) })
}

pub(super) fn with_fs_vfs<R>(f: impl FnOnce(&VfsManager, &FsContext) -> R) -> Option<R> {
    let index = cpu::current();
    let vfs = VFS[index].load(Ordering::Acquire);
    let context = FS[index].load(Ordering::Acquire);
    if vfs.is_null() || context.is_null() {
        return None;
    }
    Some(unsafe { f(&*vfs, &*context) })
}

pub(super) fn fs_errno(error: FsError) -> u64 {
    match error {
        FsError::NotFound | FsError::DirNotFound => ENOENT,
        FsError::ReadOnly | FsError::ReadOnlyFs => EROFS,
        FsError::Encrypted => EACCES,
        FsError::Exists => EEXIST,
        FsError::IsDir => EISDIR,
        FsError::NotDir => ENOTDIR,
        FsError::DirNotEmpty => ENOTEMPTY,
        FsError::Busy => EBUSY,
        FsError::NotFat
        | FsError::SectorSize
        | FsError::InvalidName
        | FsError::UnsupportedFeature => EINVAL,
        FsError::NoDrive
        | FsError::DriveOffline
        | FsError::DriveNotFound
        | FsError::NoMount
        | FsError::NoBootVolume
        | FsError::UnsupportedFs => ENODEV,
        FsError::NoSpace => ENOSPC,
        FsError::BufferTooSmall => EFBIG,
        FsError::BadSignature
        | FsError::ReadError
        | FsError::WriteError
        | FsError::PartitionNotFound
        | FsError::Corrupt
        | FsError::Timeout => EIO,
    }
}

pub fn open(path: &str, flags: u64) -> Result<u64, u64> {
    if flags & !abi::O_VALID != 0 || path.is_empty() {
        return Err(EINVAL);
    }
    let access = match access_mode(flags) {
        O_RDONLY => Access::Read,
        O_WRONLY => Access::Write,
        O_RDWR => Access::ReadWrite,
        _ => return Err(EINVAL),
    };
    let create = flags & O_CREAT != 0;
    let truncate = flags & O_TRUNC != 0;
    if (create || truncate) && !access.writable() {
        return Err(EINVAL);
    }
    if path.len() > config::PATH_LIMIT {
        return Err(EINVAL);
    }
    if flags & O_STREAM != 0 {
        if !access.writable() {
            return Err(EINVAL);
        }
        let target = match with_fs_vfs(|vfs, context| vfs.create_target_in(context, path)) {
            Some(Ok(target)) => target,
            Some(Err(error)) => return Err(fs_errno(error)),
            None => return Err(ENODEV),
        };
        let stream = match with_vfs(|vfs| vfs.create_stream(&target)) {
            Some(Ok(stream)) => stream,
            Some(Err(error)) => return Err(fs_errno(error)),
            None => return Err(ENODEV),
        };
        let entry = Entry {
            access,
            kind: EntryKind::Stream(stream),
            dirty: true,
        };
        return match with_table(|table| table.insert(entry)) {
            Some(result) => result,
            None => Err(ENODEV),
        };
    }
    if access.readable() {
        match with_fs_vfs(|vfs, context| list_directory(vfs, context, path)) {
            Some(Ok(entries)) => {
                if access.writable() {
                    return Err(EISDIR);
                }
                let kind = EntryKind::Dir { entries, index: 0 };
                let entry = Entry {
                    access,
                    kind,
                    dirty: false,
                };
                return match with_table(|table| table.insert(entry)) {
                    Some(result) => result,
                    None => Err(ENODEV),
                };
            }
            Some(Err(error)) if directory_error(error) => {}
            Some(Err(error)) => return Err(fs_errno(error)),
            None => return Err(ENODEV),
        }
    }
    let buffer_budget = match with_table(|table| table.available_buffer()) {
        Some(value) => value,
        None => return Err(ENODEV),
    };
    let backing = match with_fs_vfs(|vfs, context| {
        open_backing(vfs, context, path, access, create, truncate, buffer_budget)
    }) {
        Some(result) => result?,
        None => return Err(ENODEV),
    };
    let kind = EntryKind::File {
        target: backing.target,
        reader: backing.reader,
        data: backing.data,
        offset: 0,
    };
    let dirty = backing.created || truncate;
    let entry = Entry {
        access,
        kind,
        dirty,
    };
    match with_table(|table| table.insert(entry)) {
        Some(result) => result,
        None => Err(ENODEV),
    }
}

pub fn close(fd: u64) -> Result<(), u64> {
    let entry = match with_table(|table| table.take(fd)) {
        Some(result) => result?,
        None => return Err(ENODEV),
    };
    match entry.kind {
        EntryKind::File { target, data, .. } => {
            if entry.dirty && entry.access.writable() {
                let result = match with_vfs(|vfs| vfs.write_target(&target, &data)) {
                    Some(result) => result,
                    None => return Err(ENODEV),
                };
                result.map_err(fs_errno)?;
            }
        }
        EntryKind::Stream(mut stream) => {
            stream.finish().map_err(fs_errno)?;
        }
        EntryKind::Dir { .. } => {}
    }
    Ok(())
}

pub fn seek(fd: u64, offset: i64, whence: u64) -> Result<u64, u64> {
    let result = with_table(|table| {
        let entry = table.entry(fd)?;
        let (length, current) = match &entry.kind {
            EntryKind::Dir { .. } => return Err(EISDIR),
            EntryKind::Stream(_) => return Err(EINVAL),
            EntryKind::File {
                reader,
                data,
                offset,
                ..
            } => {
                let length = if entry.access == Access::Read {
                    reader.as_ref().map_or(0, |handle| handle.size())
                } else {
                    data.len() as u64
                };
                (length, *offset as u64)
            }
        };
        let base = match whence {
            0 => 0i64,
            1 => current as i64,
            2 => length as i64,
            _ => return Err(EINVAL),
        };
        let next = base.checked_add(offset).ok_or(EINVAL)?;
        if next < 0 {
            return Err(EINVAL);
        }
        let next = next as u64;
        let next_offset = usize::try_from(next).map_err(|_| EINVAL)?;
        if let EntryKind::File { offset, .. } = &mut entry.kind {
            *offset = next_offset;
        }
        Ok(next)
    });
    result.ok_or(ENODEV)?
}

pub fn read_at(fd: u64, offset: u64, out: &mut [u8]) -> Result<usize, u64> {
    let result = with_table(|table| {
        let entry = table.entry(fd)?;
        if entry.access != Access::Read {
            return Err(EBADF);
        }
        let EntryKind::File { reader, .. } = &mut entry.kind else {
            return Err(EISDIR);
        };
        let Some(reader) = reader.as_mut() else {
            return Err(EIO);
        };
        let Some(result) = with_vfs(|vfs| vfs.read_handle_at(reader, offset, out)) else {
            return Err(ENODEV);
        };
        result.map_err(fs_errno)
    });
    result.ok_or(ENODEV)?
}

pub fn read_size(fd: u64) -> Result<u64, u64> {
    let result = with_table(|table| {
        let entry = table.entry(fd)?;
        if entry.access != Access::Read {
            return Err(EBADF);
        }
        let EntryKind::File { reader, .. } = &entry.kind else {
            return Err(EISDIR);
        };
        let Some(reader) = reader.as_ref() else {
            return Err(EIO);
        };
        Ok(reader.size())
    });
    result.ok_or(ENODEV)?
}

pub fn read(fd: u64, out: &mut [u8]) -> Result<usize, u64> {
    if out.is_empty() {
        return Ok(0);
    }
    let result = with_table(|table| {
        let entry = table.entry(fd)?;
        if !entry.access.readable() {
            return Err(EBADF);
        }
        if matches!(&entry.kind, EntryKind::Stream(_)) {
            return Err(EINVAL);
        }
        let EntryKind::File {
            reader,
            data,
            offset,
            ..
        } = &mut entry.kind
        else {
            return Err(EISDIR);
        };
        if entry.access == Access::Read {
            let limit = out.len().min(config::IO_CHUNK);
            let Some(reader) = reader.as_mut() else {
                return Err(EIO);
            };
            let position = *offset as u64;
            let Some(result) = with_vfs(|vfs| vfs.read_handle_at(reader, position, &mut out[..limit]))
            else {
                return Err(ENODEV);
            };
            let count = result.map_err(fs_errno)?;
            *offset += count;
            Ok(count)
        } else {
            Ok(file_buffer::read_buffered(
                data,
                offset,
                out,
                config::IO_CHUNK,
            ))
        }
    });
    result.ok_or(ENODEV)?
}

pub fn readdir(fd: u64, out: &mut [u8]) -> Result<usize, u64> {
    let result = with_table(|table| {
        let entry = table.entry(fd)?;
        if !entry.access.readable() {
            return Err(EBADF);
        }
        let EntryKind::Dir { entries, index } = &mut entry.kind else {
            return Err(ENOTDIR);
        };
        let Some(item) = entries.get(*index) else {
            return Ok(0);
        };
        let name = item.name.as_bytes();
        let total = abi::DIRENT_HEADER + name.len();
        if out.len() < total {
            return Err(EINVAL);
        }
        out[..4].copy_from_slice(&(name.len() as u32).to_le_bytes());
        out[4] = if item.is_dir { DIRENT_DIR } else { DIRENT_FILE };
        out[5..8].fill(0);
        out[8..16].copy_from_slice(&item.size.to_le_bytes());
        out[abi::DIRENT_HEADER..total].copy_from_slice(name);
        *index += 1;
        Ok(total)
    });
    result.ok_or(ENODEV)?
}

pub fn write(fd: u64, data: &[u8]) -> Result<usize, u64> {
    let result = with_table(|table| {
        let entry = table.entry(fd)?;
        if !entry.access.writable() {
            return Err(EBADF);
        }
        if let EntryKind::Stream(stream) = &mut entry.kind {
            let written = stream.write(data).map_err(fs_errno)?;
            entry.dirty = true;
            return Ok(written);
        }
        let EntryKind::File { data: file, offset, .. } = &mut entry.kind else {
            return Err(EISDIR);
        };
        let Some(end) = offset.checked_add(data.len()) else {
            return Err(EFBIG);
        };
        if end as u64 > config::FILE_SIZE_LIMIT {
            return Err(EFBIG);
        }
        if end > file.len() {
            file.try_reserve(end - file.len()).map_err(|_| ENOSPC)?;
            file.resize(end, 0);
        }
        file[*offset..end].copy_from_slice(data);
        *offset = end;
        entry.dirty = true;
        Ok(data.len())
    });
    result.ok_or(ENODEV)?
}

pub fn reserve(fd: u64, size: u64) -> Result<(), u64> {
    let result = with_table(|table| {
        let entry = table.entry(fd)?;
        if !entry.access.writable() {
            return Err(EBADF);
        }
        let EntryKind::Stream(stream) = &mut entry.kind else {
            return Err(EINVAL);
        };
        stream.reserve(size).map_err(fs_errno)
    });
    result.ok_or(ENODEV)?
}

pub fn flush() {
    let Some(entries) = with_table(|table| core::mem::take(&mut table.entries)) else {
        return;
    };
    for entry in entries.into_iter().flatten() {
        match entry.kind {
            EntryKind::File { target, data, .. } => {
                if entry.dirty && entry.access.writable() {
                    let _ = with_vfs(|vfs| vfs.write_target(&target, &data));
                }
            }
            EntryKind::Stream(mut stream) => {
                let _ = stream.finish();
            }
            EntryKind::Dir { .. } => {}
        }
    }
}

fn directory_error(error: FsError) -> bool {
    matches!(error, FsError::NotFound | FsError::DirNotFound)
}

fn list_directory(
    vfs: &VfsManager,
    context: &FsContext,
    path: &str,
) -> Result<Vec<FsEntry>, FsError> {
    let (_, entries) = vfs.list_dir_in(context, path)?;
    if entries.len() > config::DIR_ENTRY_LIMIT {
        return Err(FsError::BufferTooSmall);
    }
    Ok(entries)
}

fn index_of(fd: u64) -> Result<usize, u64> {
    if fd < FIRST_FD as u64 {
        return Err(EBADF);
    }
    let index = (fd as usize) - FIRST_FD;
    if index >= config::FD_LIMIT {
        return Err(EBADF);
    }
    Ok(index)
}

fn open_backing(
    vfs: &VfsManager,
    context: &FsContext,
    path: &str,
    access: Access,
    create: bool,
    truncate: bool,
    buffer_budget: usize,
) -> Result<Backing, u64> {
    match access {
        Access::Read => vfs
            .open_handle_in(context, path)
            .map(|(target, reader)| Backing {
                target,
                reader: Some(reader),
                data: Vec::new(),
                created: false,
            })
            .map_err(fs_errno),
        Access::Write | Access::ReadWrite => {
            if truncate {
                return match vfs.open_handle_in(context, path) {
                    Ok((target, _)) => Ok(Backing {
                        target,
                        reader: None,
                        data: Vec::new(),
                        created: false,
                    }),
                    Err(FsError::NotFound) if create => {
                        let target = vfs.create_target_in(context, path).map_err(fs_errno)?;
                        Ok(Backing {
                            target,
                            reader: None,
                            data: Vec::new(),
                            created: true,
                        })
                    }
                    Err(error) => Err(fs_errno(error)),
                };
            }
            let limit = config::FILE_SIZE_LIMIT.min(buffer_budget as u64);
            match vfs.read_file_in(context, path, limit) {
                Ok((target, data)) => Ok(Backing {
                    target,
                    reader: None,
                    data,
                    created: false,
                }),
                Err(FsError::NotFound) if create => {
                    let target = vfs.create_target_in(context, path).map_err(fs_errno)?;
                    Ok(Backing {
                        target,
                        reader: None,
                        data: Vec::new(),
                        created: true,
                    })
                }
                Err(error) => Err(fs_errno(error)),
            }
        }
    }
}
