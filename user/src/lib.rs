#![no_std]
#![feature(alloc_error_handler)]

extern crate alloc;

mod heap;
pub mod mapping;
pub mod model_meta;
pub mod shell;
pub mod versions;

use core::arch::asm;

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

pub const CAP_SYS_BOOT: u64 = 1;
pub const CAP_SYS_RAWIO: u64 = 2;
pub const CAP_SYS_MOUNT: u64 = 4;
pub const CAP_SYS_TIME: u64 = 8;
pub const CAP_KILL: u64 = 16;
pub const CAP_SYS_PTRACE: u64 = 32;
pub const CAP_SYS_TTY_CONFIG: u64 = 64;

pub const EPERM: i64 = 1;

pub const INFO_DRIVES: u64 = 0;
pub const INFO_MEM: u64 = 1;
pub const INFO_CPU: u64 = 2;

pub const NO_PARTITION: u64 = u64::MAX;

pub const LANG_EN: u64 = 0;
pub const LANG_UK: u64 = 1;

pub const DIRENT_HEADER: usize = 16;
pub const DIRENT_FILE: u8 = 0;
pub const DIRENT_DIR: u8 = 1;

pub const O_RDONLY: u64 = 0;
pub const O_WRONLY: u64 = 1;
pub const O_RDWR: u64 = 2;
pub const O_CREAT: u64 = 0x40;
pub const O_TRUNC: u64 = 0x200;
pub const O_STREAM: u64 = 0x400;

pub const PROT_READ: u64 = 0x1;
pub const PROT_WRITE: u64 = 0x2;
pub const PROT_EXEC: u64 = 0x4;

#[inline(always)]
unsafe fn syscall3(number: u64, first: u64, second: u64, third: u64) -> u64 {
    let result: u64;
    asm!(
        "syscall",
        inlateout("rax") number => result,
        in("rdi") first,
        in("rsi") second,
        in("rdx") third,
        lateout("rcx") _,
        lateout("r11") _,
        options(nostack),
    );
    result
}

#[inline(always)]
unsafe fn syscall4(number: u64, first: u64, second: u64, third: u64, fourth: u64) -> u64 {
    let result: u64;
    asm!(
        "syscall",
        inlateout("rax") number => result,
        in("rdi") first,
        in("rsi") second,
        in("rdx") third,
        in("r10") fourth,
        lateout("rcx") _,
        lateout("r11") _,
        options(nostack),
    );
    result
}

pub fn write(fd: u64, bytes: &[u8]) -> i64 {
    unsafe { syscall3(SYS_WRITE, fd, bytes.as_ptr() as u64, bytes.len() as u64) as i64 }
}

pub fn read(fd: u64, bytes: &mut [u8]) -> i64 {
    unsafe { syscall3(SYS_READ, fd, bytes.as_mut_ptr() as u64, bytes.len() as u64) as i64 }
}

pub fn yield_now() {
    unsafe {
        syscall3(SYS_YIELD, 0, 0, 0);
    }
}

pub fn uptime_ms() -> u64 {
    unsafe { syscall3(SYS_UPTIME, 0, 0, 0) }
}

pub fn available_bytes() -> u64 {
    unsafe { syscall3(SYS_AVAIL, 0, 0, 0) }
}

pub fn heap_remaining_bytes() -> u64 {
    heap::remaining_bytes()
}

pub fn open(path: &str, flags: u64) -> i64 {
    unsafe { syscall3(SYS_OPEN, path.as_ptr() as u64, path.len() as u64, flags) as i64 }
}

pub fn close(fd: u64) -> i64 {
    unsafe { syscall3(SYS_CLOSE, fd, 0, 0) as i64 }
}

pub fn mmap(hint: u64, len: u64, prot: u64) -> i64 {
    unsafe { syscall3(SYS_MMAP, hint, len, prot) as i64 }
}

pub fn munmap(addr: u64, len: u64) -> i64 {
    unsafe { syscall3(SYS_MUNMAP, addr, len, 0) as i64 }
}

pub fn mmap_file(fd: u64, offset: u64, len: u64) -> i64 {
    unsafe { syscall3(SYS_MMAP_FILE, fd, offset, len) as i64 }
}

pub fn map_fill(fd: u64, offset: u64, addr: u64, len: u64) -> i64 {
    unsafe { syscall4(SYS_MAP_FILL, fd, offset, addr, len) as i64 }
}

pub fn brk(addr: u64) -> i64 {
    unsafe { syscall3(SYS_BRK, addr, 0, 0) as i64 }
}

pub fn getcwd(buffer: &mut [u8]) -> i64 {
    unsafe { syscall3(SYS_GETCWD, buffer.as_mut_ptr() as u64, buffer.len() as u64, 0) as i64 }
}

pub fn chdir(path: &str) -> i64 {
    unsafe { syscall3(SYS_CHDIR, path.as_ptr() as u64, path.len() as u64, 0) as i64 }
}

pub fn readdir(fd: u64, buffer: &mut [u8]) -> i64 {
    unsafe { syscall3(SYS_READDIR, fd, buffer.as_mut_ptr() as u64, buffer.len() as u64) as i64 }
}

pub fn mkdir(path: &str) -> i64 {
    unsafe { syscall3(SYS_MKDIR, path.as_ptr() as u64, path.len() as u64, 0) as i64 }
}

pub fn unlink(path: &str) -> i64 {
    unsafe { syscall3(SYS_UNLINK, path.as_ptr() as u64, path.len() as u64, 0) as i64 }
}

pub fn rmdir(path: &str) -> i64 {
    unsafe { syscall3(SYS_RMDIR, path.as_ptr() as u64, path.len() as u64, 0) as i64 }
}

pub fn info(op: u64, buffer: &mut [u8]) -> i64 {
    unsafe { syscall3(SYS_INFO, op, buffer.as_mut_ptr() as u64, buffer.len() as u64) as i64 }
}

pub fn drive(id: u8, partition: Option<u32>, buffer: &mut [u8]) -> i64 {
    let part = match partition {
        Some(number) => number as u64,
        None => NO_PARTITION,
    };
    unsafe {
        syscall4(
            SYS_DRIVE,
            id as u64,
            part,
            buffer.as_mut_ptr() as u64,
            buffer.len() as u64,
        ) as i64
    }
}

pub fn lang() -> u64 {
    unsafe { syscall3(SYS_LANG, 0, 0, 0) }
}

pub fn set_style(style: u8) -> i64 {
    unsafe { syscall3(SYS_STYLE, style as u64, 0, 0) as i64 }
}

pub fn term_columns() -> u64 {
    unsafe { syscall3(SYS_TERM, 0, 0, 0) }
}

pub fn clear_screen() -> i64 {
    unsafe { syscall3(SYS_TERM, 1, 0, 0) as i64 }
}

pub fn ram_indicator(value: u64) -> i64 {
    unsafe { syscall3(SYS_TERM, 2, value, 0) as i64 }
}

pub fn set_lang(language: u64) -> i64 {
    unsafe { syscall3(SYS_SET_LANG, language, 0, 0) as i64 }
}

pub fn theme_get() -> i64 {
    unsafe { syscall3(SYS_THEME, 0, 0, 0) as i64 }
}

pub fn theme_set(kind: u64) -> i64 {
    unsafe { syscall3(SYS_THEME, 1, kind, 0) as i64 }
}

pub fn reboot(mode: u64) -> i64 {
    unsafe { syscall3(SYS_REBOOT, mode, 0, 0) as i64 }
}

pub fn shutdown() -> i64 {
    reboot(2)
}

pub fn keys(mode: u64, layout: u64) -> i64 {
    unsafe { syscall3(SYS_KEYS, mode, layout, 0) as i64 }
}

pub fn build_info(buffer: &mut [u8]) -> i64 {
    unsafe { syscall3(SYS_BUILD, buffer.as_mut_ptr() as u64, buffer.len() as u64, 0) as i64 }
}

pub fn exec(path: &str) -> i64 {
    unsafe { syscall3(SYS_EXEC, path.as_ptr() as u64, path.len() as u64, 0) as i64 }
}

pub fn spawn(path: &str) -> i64 {
    unsafe { syscall3(SYS_SPAWN, path.as_ptr() as u64, path.len() as u64, 0) as i64 }
}

pub fn spawn_args(path: &str, args: &str) -> i64 {
    unsafe {
        syscall4(
            SYS_SPAWN,
            path.as_ptr() as u64,
            path.len() as u64,
            args.as_ptr() as u64,
            args.len() as u64,
        ) as i64
    }
}

pub fn args(buffer: &mut [u8]) -> i64 {
    unsafe { syscall3(SYS_ARGS, buffer.as_mut_ptr() as u64, buffer.len() as u64, 0) as i64 }
}

pub fn set_prompt(prompt: &str, hint: &str) -> i64 {
    unsafe {
        syscall4(
            SYS_PROMPT,
            prompt.as_ptr() as u64,
            prompt.len() as u64,
            hint.as_ptr() as u64,
            hint.len() as u64,
        ) as i64
    }
}

pub fn set_busy(busy: bool) -> i64 {
    unsafe { syscall3(SYS_BUSY, busy as u64, 0, 0) as i64 }
}

pub struct Busy;

impl Busy {
    pub fn new() -> Self {
        let _ = set_busy(true);
        Self
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        let _ = set_busy(false);
    }
}

pub fn cancel() -> u64 {
    unsafe { syscall3(SYS_CANCEL, 0, 0, 0) }
}

pub fn wait(pid: u64) -> i64 {
    unsafe { syscall3(SYS_WAIT, pid, 0, 0) as i64 }
}

pub fn edit(path: &str) -> i64 {
    unsafe { syscall3(SYS_EDIT, path.as_ptr() as u64, path.len() as u64, 0) as i64 }
}

pub fn pager(path: &str) -> i64 {
    unsafe { syscall3(SYS_PAGER, path.as_ptr() as u64, path.len() as u64, 0) as i64 }
}

pub fn getpid() -> u64 {
    unsafe { syscall3(SYS_GETPID, 0, 0, 0) }
}

pub fn cap_get() -> u64 {
    unsafe { syscall3(SYS_CAP_GET, 0, 0, 0) }
}

pub fn cap_drop(mask: u64) -> i64 {
    unsafe { syscall3(SYS_CAP_DROP, mask, 0, 0) as i64 }
}

pub fn lseek(fd: u64, offset: i64, whence: u64) -> i64 {
    unsafe { syscall3(SYS_LSEEK, fd, offset as u64, whence) as i64 }
}

pub fn progress(done: u64, total: u64, kind: u64) -> i64 {
    unsafe { syscall3(SYS_PROGRESS, done, total, kind) as i64 }
}

pub fn progress_wait(kind: u64) -> i64 {
    unsafe { syscall3(SYS_PROGRESS, 0, u64::MAX, kind) as i64 }
}

pub fn savelog() -> i64 {
    unsafe { syscall3(SYS_SAVELOG, 0, 0, 0) as i64 }
}

pub fn reserve(fd: u64, size: u64) -> i64 {
    unsafe { syscall3(SYS_RESERVE, fd, size, 0) as i64 }
}

pub fn exit(code: u64) -> ! {
    unsafe {
        syscall3(SYS_EXIT, code, 0, 0);
    }
    loop {
        core::hint::spin_loop();
    }
}

struct Console;

impl core::fmt::Write for Console {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        write(1, text.as_bytes());
        Ok(())
    }
}

pub fn print_args(args: core::fmt::Arguments) {
    let _ = core::fmt::write(&mut Console, args);
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::print_args(core::format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! println {
    () => {
        $crate::print!("\n")
    };
    ($($arg:tt)*) => {
        $crate::print!("{}\n", core::format_args!($($arg)*))
    };
}

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    write(2, b"user program panicked\n");
    exit(101)
}
