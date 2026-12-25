pub const SYS_READ: u64 = 0;
pub const SYS_WRITE: u64 = 1;
pub const SYS_EXIT: u64 = 2;
pub const SYS_YIELD: u64 = 3;
pub const SYS_UPTIME: u64 = 4;
pub const SYS_OPEN: u64 = 5;
pub const SYS_CLOSE: u64 = 6;
pub const SYS_MMAP: u64 = 7;
pub const SYS_MUNMAP: u64 = 8;
pub const SYS_BRK: u64 = 9;
pub const SYS_GETCWD: u64 = 10;
pub const SYS_CHDIR: u64 = 11;
pub const SYS_READDIR: u64 = 12;
pub const SYS_MKDIR: u64 = 13;
pub const SYS_UNLINK: u64 = 14;
pub const SYS_LANG: u64 = 15;
pub const SYS_STYLE: u64 = 16;
pub const SYS_TERM: u64 = 17;
pub const SYS_SET_LANG: u64 = 18;
pub const SYS_REBOOT: u64 = 19;
pub const SYS_KEYS: u64 = 20;
pub const SYS_BUILD: u64 = 21;
pub const SYS_INFO: u64 = 22;
pub const SYS_DRIVE: u64 = 23;
pub const SYS_RMDIR: u64 = 24;
pub const SYS_EXEC: u64 = 25;
pub const SYS_SPAWN: u64 = 26;
pub const SYS_WAIT: u64 = 27;
pub const SYS_GETPID: u64 = 28;
pub const SYS_CAP_DROP: u64 = 29;
pub const SYS_CAP_GET: u64 = 30;
pub const SYS_EDIT: u64 = 32;
pub const SYS_LSEEK: u64 = 33;
pub const SYS_PROGRESS: u64 = 34;
pub const SYS_MMAP_FILE: u64 = 35;
pub const SYS_MAP_FILL: u64 = 36;
pub const SYS_ARGS: u64 = 37;
pub const SYS_PROMPT: u64 = 38;
pub const SYS_BUSY: u64 = 39;
pub const SYS_CANCEL: u64 = 40;
pub const SYS_SAVELOG: u64 = 41;
pub const SYS_RESERVE: u64 = 42;
pub const SYS_AVAIL: u64 = 43;
pub const SYS_THEME: u64 = 44;
pub const SYS_PAGER: u64 = 45;

pub const INFO_DRIVES: u64 = 0;
pub const INFO_MEM: u64 = 1;
pub const INFO_CPU: u64 = 2;

pub const NO_PARTITION: u64 = u64::MAX;

pub const LANG_EN: u64 = 0;
pub const LANG_UK: u64 = 1;

pub const DIRENT_HEADER: usize = 16;
pub const DIRENT_FILE: u8 = 0;
pub const DIRENT_DIR: u8 = 1;

pub const EXIT_OK: u64 = 0x600d;
pub const EXIT_FAULT_BASE: u64 = 0x100;

pub const O_ACCMODE: u64 = 0x3;
pub const O_RDONLY: u64 = 0;
pub const O_WRONLY: u64 = 1;
pub const O_RDWR: u64 = 2;
pub const O_CREAT: u64 = 0x40;
pub const O_TRUNC: u64 = 0x200;
pub const O_STREAM: u64 = 0x400;
pub const O_VALID: u64 = O_ACCMODE | O_CREAT | O_TRUNC | O_STREAM;

pub const PROT_READ: u64 = 0x1;
pub const PROT_WRITE: u64 = 0x2;
pub const PROT_EXEC: u64 = 0x4;
pub const PROT_VALID: u64 = PROT_READ | PROT_WRITE | PROT_EXEC;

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

pub const fn access_mode(flags: u64) -> u64 {
    flags & O_ACCMODE
}

pub const fn writable_mapping(prot: u64) -> bool {
    prot & PROT_WRITE != 0
}

pub const fn executable_mapping(prot: u64) -> bool {
    prot & PROT_EXEC != 0
}

pub const fn mapping_protection_valid(prot: u64) -> bool {
    prot & !PROT_VALID == 0 && prot & (PROT_WRITE | PROT_EXEC) != (PROT_WRITE | PROT_EXEC)
}

pub const USER_VA_BASE: u64 = 0x0000_2000_0000_0000;
pub const USER_VA_LIMIT: u64 = 0x0000_8000_0000_0000;

pub const fn errno(code: u64) -> u64 {
    (-(code as i64)) as u64
}

pub const fn user_range(pointer: u64, len: u64) -> bool {
    if pointer < USER_VA_BASE || pointer >= USER_VA_LIMIT {
        return false;
    }
    match pointer.checked_add(len) {
        Some(end) => end <= USER_VA_LIMIT,
        None => false,
    }
}

pub const fn is_user_rip(rip: u64) -> bool {
    rip < USER_VA_LIMIT
}

pub fn path_text(bytes: &[u8]) -> Option<&str> {
    if bytes.is_empty() || bytes.iter().any(|&byte| byte < 0x20 || byte == 0x7F) {
        return None;
    }
    let text = core::str::from_utf8(bytes).ok()?;
    if text.chars().any(char::is_control) {
        return None;
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::{
        access_mode, errno, executable_mapping, is_user_rip, mapping_protection_valid, path_text,
        user_range, writable_mapping, EACCES, EAGAIN, ECHILD,
        ENOENT, ENOSYS, O_ACCMODE, O_CREAT, O_RDONLY, O_RDWR, O_TRUNC, O_VALID, O_WRONLY,
        PROT_EXEC, PROT_READ, PROT_VALID, PROT_WRITE, SYS_BRK, SYS_CHDIR, SYS_CLOSE, SYS_GETCWD,
        SYS_LANG, SYS_MKDIR, SYS_MMAP, SYS_MUNMAP, SYS_OPEN, SYS_READDIR, SYS_SET_LANG, SYS_STYLE,
        SYS_TERM, SYS_UNLINK, USER_VA_BASE, USER_VA_LIMIT, SYS_REBOOT, SYS_KEYS, SYS_BUILD, SYS_INFO,
        SYS_DRIVE, SYS_RMDIR, SYS_EXEC, SYS_GETPID, SYS_SPAWN, SYS_WAIT, EXIT_FAULT_BASE,
        SYS_CAP_DROP, SYS_CAP_GET, EPERM, SYS_EDIT, SYS_LSEEK, SYS_PROGRESS, SYS_MMAP_FILE, SYS_MAP_FILL,
        SYS_ARGS, SYS_PROMPT,
        SYS_BUSY, SYS_CANCEL, SYS_AVAIL, SYS_THEME, SYS_PAGER,
    };

    #[test]
    fn syscall_numbers_stay_stable() {
        assert_eq!(SYS_OPEN, 5);
        assert_eq!(SYS_CLOSE, 6);
        assert_eq!(SYS_MMAP, 7);
        assert_eq!(SYS_MUNMAP, 8);
        assert_eq!(SYS_BRK, 9);
        assert_eq!(SYS_GETCWD, 10);
        assert_eq!(SYS_CHDIR, 11);
        assert_eq!(SYS_READDIR, 12);
        assert_eq!(SYS_MKDIR, 13);
        assert_eq!(SYS_UNLINK, 14);
        assert_eq!(SYS_LANG, 15);
        assert_eq!(SYS_STYLE, 16);
        assert_eq!(SYS_TERM, 17);
        assert_eq!(SYS_SET_LANG, 18);
        assert_eq!(SYS_REBOOT, 19);
        assert_eq!(SYS_KEYS, 20);
        assert_eq!(SYS_BUILD, 21);
        assert_eq!(SYS_INFO, 22);
        assert_eq!(SYS_DRIVE, 23);
        assert_eq!(SYS_RMDIR, 24);
        assert_eq!(SYS_EXEC, 25);
        assert_eq!(SYS_SPAWN, 26);
        assert_eq!(SYS_WAIT, 27);
        assert_eq!(SYS_GETPID, 28);
        assert_eq!(SYS_CAP_DROP, 29);
        assert_eq!(SYS_CAP_GET, 30);
        assert_eq!(SYS_EDIT, 32);
        assert_eq!(SYS_LSEEK, 33);
        assert_eq!(SYS_PROGRESS, 34);
        assert_eq!(SYS_MMAP_FILE, 35);
        assert_eq!(SYS_MAP_FILL, 36);
        assert_eq!(SYS_ARGS, 37);
        assert_eq!(SYS_PROMPT, 38);
        assert_eq!(SYS_BUSY, 39);
        assert_eq!(SYS_CANCEL, 40);
        assert_eq!(SYS_AVAIL, 43);
        assert_eq!(SYS_THEME, 44);
        assert_eq!(SYS_PAGER, 45);
        assert_eq!(EXIT_FAULT_BASE, 0x100);
    }

    #[test]
    fn open_flags_split_into_access_and_modifiers() {
        assert_eq!(O_ACCMODE, 3);
        assert_eq!(access_mode(O_RDONLY | O_CREAT), 0);
        assert_eq!(access_mode(O_WRONLY | O_TRUNC), 1);
        assert_eq!(access_mode(O_RDWR | O_CREAT | O_TRUNC), 2);
        assert_eq!(O_VALID, 0x643);
    }

    #[test]
    fn mapping_protection_reads_individual_bits() {
        assert!(writable_mapping(PROT_READ | PROT_WRITE));
        assert!(!writable_mapping(PROT_READ));
        assert!(executable_mapping(PROT_READ | PROT_EXEC));
        assert!(!executable_mapping(PROT_WRITE));
        assert_eq!(PROT_VALID, PROT_READ | PROT_WRITE | PROT_EXEC);
    }

    #[test]
    fn mapping_protection_is_valid_only_for_wxorx() {
        assert!(mapping_protection_valid(0));
        assert!(mapping_protection_valid(PROT_READ));
        assert!(mapping_protection_valid(PROT_READ | PROT_WRITE));
        assert!(mapping_protection_valid(PROT_READ | PROT_EXEC));
        assert!(!mapping_protection_valid(PROT_WRITE | PROT_EXEC));
        assert!(!mapping_protection_valid(PROT_READ | PROT_WRITE | PROT_EXEC));
        assert!(!mapping_protection_valid(0x8));
    }

    #[test]
    fn errno_is_the_negated_code() {
        assert_eq!(errno(EPERM), (-1i64) as u64);
        assert_eq!(errno(ENOENT), (-2i64) as u64);
        assert_eq!(errno(ECHILD), (-10i64) as u64);
        assert_eq!(errno(EAGAIN), (-11i64) as u64);
        assert_eq!(errno(EACCES), (-13i64) as u64);
        assert_eq!(errno(ENOSYS), (-38i64) as u64);
    }

    #[test]
    fn accepts_addresses_inside_the_user_window() {
        assert!(user_range(USER_VA_BASE, 0));
        assert!(user_range(USER_VA_BASE, 0x2000));
        assert!(user_range(USER_VA_BASE + 0x1000, 0x2000));
        assert!(user_range(USER_VA_LIMIT - 1, 1));
    }

    #[test]
    fn rejects_addresses_outside_the_user_window() {
        assert!(!user_range(0, 0));
        assert!(!user_range(0x1000, 0x2000));
        assert!(!user_range(USER_VA_BASE - 1, 1));
        assert!(!user_range(USER_VA_LIMIT, 0));
        assert!(!user_range(USER_VA_LIMIT, 1));
        assert!(!user_range(u64::MAX, 0));
        assert!(!user_range(0xFFFF_8000_0000_0000, 8));
    }

    #[test]
    fn user_range_spans_pages_without_crossing_the_window() {
        assert!(user_range(USER_VA_BASE, 4096));
        assert!(user_range(USER_VA_BASE + 4095, 2));
        assert!(user_range(USER_VA_LIMIT - 4096, 4096));
        assert!(!user_range(USER_VA_LIMIT - 4095, 4096));
    }

    #[test]
    fn rejects_overflow_and_ranges_past_the_limit() {
        assert!(!user_range(USER_VA_LIMIT - 1, 2));
        assert!(!user_range(u64::MAX - 1, 2));
        assert!(!user_range(0xFFFF_FFFF_FFFF_F000, 0x2000));
    }

    #[test]
    fn only_canonical_low_return_addresses_are_accepted() {
        assert!(is_user_rip(0));
        assert!(is_user_rip(USER_VA_LIMIT - 1));
        assert!(!is_user_rip(USER_VA_LIMIT));
        assert!(!is_user_rip(0xFFFF_8000_0000_0000));
        assert!(!is_user_rip(u64::MAX));
    }

    #[test]
    fn path_text_accepts_printable_utf8_only() {
        assert_eq!(path_text(b"hello.elf"), Some("hello.elf"));
        assert_eq!(path_text(b"a/b\\c d.txt"), Some("a/b\\c d.txt"));
        assert_eq!(path_text(b".."), Some(".."));
        assert_eq!(path_text("ім'я.txt".as_bytes()), Some("ім'я.txt"));
        assert_eq!(path_text(b"a\xC2\xA9b"), Some("a\u{a9}b"));
    }

    #[test]
    fn path_text_rejects_empty_nul_and_control_characters() {
        assert_eq!(path_text(b""), None);
        assert_eq!(path_text(b"\0"), None);
        assert_eq!(path_text(b"a\0b"), None);
        assert_eq!(path_text(b"a\nb"), None);
        assert_eq!(path_text(b"a\rb"), None);
        assert_eq!(path_text(b"a\tb"), None);
        assert_eq!(path_text(b"a\x1Bb"), None);
        assert_eq!(path_text(b"a\x7Fb"), None);
        assert_eq!(path_text(b"a\xC2\x80b"), None);
        assert_eq!(path_text(b"a\xC2\x9Fb"), None);
    }

    #[test]
    fn path_text_rejects_invalid_utf8() {
        assert_eq!(path_text(b"a\xFFb"), None);
        assert_eq!(path_text(b"a\xC3"), None);
        assert_eq!(path_text(b"\xC0\xAF"), None);
    }
}

