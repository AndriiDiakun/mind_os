use crate::i18n::{text, Lang, Msg};

pub const EPERM: u64 = 1;
pub const ENOENT: u64 = 2;
pub const EIO: u64 = 5;
pub const EBADF: u64 = 9;
pub const ECHILD: u64 = 10;
pub const EAGAIN: u64 = 11;
pub const ENOMEM: u64 = 12;
pub const EACCES: u64 = 13;
pub const EFAULT: u64 = 14;
pub const EBUSY: u64 = 16;
pub const EEXIST: u64 = 17;
pub const ENODEV: u64 = 19;
pub const ENOTDIR: u64 = 20;
pub const EISDIR: u64 = 21;
pub const EINVAL: u64 = 22;
pub const EMFILE: u64 = 24;
pub const EFBIG: u64 = 27;
pub const ENOSPC: u64 = 28;
pub const EROFS: u64 = 30;
pub const ERANGE: u64 = 34;
pub const ENAMETOOLONG: u64 = 36;
pub const ENOSYS: u64 = 38;
pub const ENOTEMPTY: u64 = 39;

pub fn text_for(code: i64, lang: Lang) -> &'static str {
    let message = match (-code) as u64 {
        ENOENT => Msg::ErrNotFound,
        EPERM => Msg::ErrPermission,
        EIO => Msg::ErrIo,
        EBADF => Msg::ErrBadFd,
        ECHILD => Msg::ErrNotFound,
        EAGAIN => Msg::ErrBusy,
        ENOMEM => Msg::ErrNoMemory,
        EACCES => Msg::ErrAccess,
        EFAULT => Msg::ErrAccess,
        EBUSY => Msg::ErrBusy,
        EEXIST => Msg::ErrExists,
        ENODEV => Msg::ErrDevice,
        ENOTDIR => Msg::ErrNotDir,
        EISDIR => Msg::ErrIsDir,
        EINVAL => Msg::ErrInvalidArg,
        EMFILE => Msg::ErrTooManyFiles,
        EFBIG => Msg::ErrBufferTooSmall,
        ENOSPC => Msg::ErrNoSpace,
        EROFS => Msg::ErrReadOnlyFs,
        ERANGE => Msg::ErrBufferTooSmall,
        ENAMETOOLONG => Msg::ErrInvalidName,
        ENOSYS => Msg::ErrUnsupportedFeature,
        ENOTEMPTY => Msg::ErrDirNotEmpty,
        _ => Msg::ErrOperation,
    };
    text(message, lang)
}
