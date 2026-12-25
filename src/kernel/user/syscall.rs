use alloc::format;
use alloc::string::String;
use alloc::vec;
use core::arch::global_asm;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use x86_64::instructions::interrupts;
use x86_64::registers::model_specific::{Efer, EferFlags, LStar, SFMask, Star};
use x86_64::registers::rflags::RFlags;
use x86_64::structures::idt::InterruptDescriptorTable;
use x86_64::{PrivilegeLevel, VirtAddr};

use super::abi::{
    self, errno, is_user_rip, EBUSY, EFAULT, EINVAL, ENAMETOOLONG, ENODEV, ENOMEM, ENOSYS, EPERM,
    EIO, ERANGE,
};
pub use super::abi::{
    EXIT_OK, NO_PARTITION, SYS_BRK, SYS_BUILD, SYS_CAP_DROP, SYS_CAP_GET, SYS_CHDIR, SYS_CLOSE,
    SYS_DRIVE, SYS_EXEC, SYS_EXIT, SYS_GETCWD, SYS_GETPID, SYS_INFO, SYS_KEYS, SYS_LANG, SYS_MKDIR,
    SYS_MMAP, SYS_MUNMAP, SYS_OPEN, SYS_READ, SYS_READDIR, SYS_REBOOT, SYS_RMDIR, SYS_SET_LANG,
    SYS_SPAWN, SYS_STYLE, SYS_TERM, SYS_UNLINK, SYS_UPTIME, SYS_WAIT, SYS_WRITE, SYS_YIELD,
    SYS_EDIT, SYS_LSEEK, SYS_PROGRESS, SYS_MMAP_FILE, SYS_MAP_FILL, SYS_ARGS, SYS_PROMPT,
    SYS_BUSY, SYS_CANCEL, SYS_SAVELOG, SYS_RESERVE, SYS_AVAIL, SYS_THEME, SYS_PAGER,
};
use super::cap::{CapSet, CAP_SYS_BOOT, CAP_SYS_MOUNT, CAP_SYS_TTY_CONFIG};
use super::config;
use super::context::UserContext;
use super::{entry, fault, file, fsops, mem, memory};
use crate::kernel::cpu::{self, MAX_CPUS};
use crate::kernel::drivers::keymap::{self, KeyboardLayout};
use crate::kernel::interrupts::gdt;
use crate::kernel::utils::bootlog;
use crate::kernel::memory::paging::{
    kpti,
    layout::{kpti_data, PAGE_SIZE},
};
use crate::kernel::memory::FRAME_ALLOCATOR;
use crate::kernel::services::{console, input};
use crate::kernel::sysinfo;
use crate::kernel::utils::i18n::{current_lang, set_lang, Lang};
use crate::kernel::utils::{buildinfo, reboot};
use mindos_common::style::Style;
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::timer;

pub const SYSCALL_VECTOR: usize = 0x80;

const ACTION_RESUME: u64 = 0;
const ACTION_EXIT: u64 = 1;
const ACTION_YIELD: u64 = 2;
const ACTION_EXEC: u64 = 3;
const IO_CHUNK: usize = config::IO_CHUNK;
const FILE_CHUNK: usize = 64 * 1024;
const MAX_WRITE: u64 = 64 * 1024;
const INFO_MAX: u64 = 16 * 1024;

static EXIT_CODE: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static WRITE_BYTES: AtomicU64 = AtomicU64::new(0);
static READ_BYTES: AtomicU64 = AtomicU64::new(0);
static FAULT_COUNT: AtomicU64 = AtomicU64::new(0);
static EXITED: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
static YIELD_CONTEXT: [SpinMutex<Option<UserContext>>; MAX_CPUS] =
    [const { SpinMutex::new(None) }; MAX_CPUS];
static EXEC_REQUEST: [SpinMutex<Option<(UserContext, String)>>; MAX_CPUS] =
    [const { SpinMutex::new(None) }; MAX_CPUS];
static SPAWN_REQUEST: [SpinMutex<Option<(UserContext, String, String)>>; MAX_CPUS] =
    [const { SpinMutex::new(None) }; MAX_CPUS];
static WAIT_REQUEST: [SpinMutex<Option<(UserContext, Option<u32>)>>; MAX_CPUS] =
    [const { SpinMutex::new(None) }; MAX_CPUS];
static EDIT_REQUEST: [SpinMutex<Option<(UserContext, String)>>; MAX_CPUS] =
    [const { SpinMutex::new(None) }; MAX_CPUS];
static PAGER_REQUEST: [SpinMutex<Option<(UserContext, String)>>; MAX_CPUS] =
    [const { SpinMutex::new(None) }; MAX_CPUS];
static CURRENT_PID: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static CAPS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static ARGS_PTR: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static ARGS_LEN: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

global_asm!(
    ".global syscall_entry",
    "syscall_entry:",
    "mov qword ptr gs:[{rax_slot}], rax",
    "mov rax, qword ptr gs:[{kernel_cr3}]",
    "mov cr3, rax",
    "cld",
    "push r15",
    "push r14",
    "push r13",
    "push r12",
    "push r11",
    "push r10",
    "push r9",
    "push r8",
    "push rbp",
    "push rdi",
    "push rsi",
    "push rdx",
    "push rcx",
    "push rbx",
    "push qword ptr gs:[{rax_slot}]",
    "mov rcx, qword ptr gs:[{fpu_ptr}]",
    "test rcx, rcx",
    "jz 8f",
    "mov eax, dword ptr gs:[{fpu_mask}]",
    "test eax, eax",
    "jz 9f",
    "xor edx, edx",
    "xsave64 [rcx]",
    "jmp 8f",
    "9:",
    "fxsave64 [rcx]",
    "8:",
    "mov rdi, rsp",
    "call syscall_dispatch",
    "test rax, rax",
    "jnz 2f",
    "mov rcx, qword ptr gs:[{fpu_ptr}]",
    "test rcx, rcx",
    "jz 8f",
    "mov eax, dword ptr gs:[{fpu_mask}]",
    "test eax, eax",
    "jz 9f",
    "xor edx, edx",
    "xrstor64 [rcx]",
    "jmp 8f",
    "9:",
    "fxrstor64 [rcx]",
    "8:",
    "mov rax, qword ptr gs:[{user_cr3}]",
    "test rax, rax",
    "jz 3f",
    "mov cr3, rax",
    "3:",
    "pop rax",
    "pop rbx",
    "pop rcx",
    "pop rdx",
    "pop rsi",
    "pop rdi",
    "pop rbp",
    "pop r8",
    "pop r9",
    "pop r10",
    "pop r11",
    "pop r12",
    "pop r13",
    "pop r14",
    "pop r15",
    "iretq",
    "2:",
    "cmp rax, 2",
    "je 4f",
    "cmp rax, 3",
    "je 5f",
    "call syscall_exit",
    "ud2",
    "4:",
    "call syscall_yield",
    "ud2",
    "5:",
    "call syscall_exec",
    "ud2",
    kernel_cr3 = const kpti_data::KERNEL_CR3,
    user_cr3 = const kpti_data::USER_CR3,
    rax_slot = const kpti_data::USER_RAX,
    fpu_ptr = const kpti_data::FPU_PTR,
    fpu_mask = const kpti_data::FPU_MASK,
);

extern "sysv64" {
    fn syscall_entry();
    fn syscall_fast_entry();
}

const SYSCALL_STACK_PAGES: usize = 16;

static SYSCALL_STACK_BASE: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static SYSCALL_STACK_TOP: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

global_asm!(
    ".global syscall_fast_entry",
    "syscall_fast_entry:",
    "mov qword ptr gs:[{user_rsp}], rsp",
    "mov qword ptr gs:[{rax_slot}], rax",
    "mov rsp, qword ptr gs:[{stack_top}]",
    "mov rax, qword ptr gs:[{kernel_cr3}]",
    "mov cr3, rax",
    "push 0",
    "push qword ptr gs:[{user_rsp}]",
    "push r11",
    "push 0",
    "push rcx",
    "push r15",
    "push r14",
    "push r13",
    "push r12",
    "push r11",
    "push r10",
    "push r9",
    "push r8",
    "push rbp",
    "push rdi",
    "push rsi",
    "push rdx",
    "push rcx",
    "push rbx",
    "push qword ptr gs:[{rax_slot}]",
    "mov rcx, qword ptr gs:[{fpu_ptr}]",
    "test rcx, rcx",
    "jz 8f",
    "mov eax, dword ptr gs:[{fpu_mask}]",
    "test eax, eax",
    "jz 9f",
    "xor edx, edx",
    "xsave64 [rcx]",
    "jmp 8f",
    "9:",
    "fxsave64 [rcx]",
    "8:",
    "mov rdi, rsp",
    "call syscall_dispatch",
    "test rax, rax",
    "jnz 5f",
    "mov rcx, qword ptr gs:[{fpu_ptr}]",
    "test rcx, rcx",
    "jz 8f",
    "mov eax, dword ptr gs:[{fpu_mask}]",
    "test eax, eax",
    "jz 9f",
    "xor edx, edx",
    "xrstor64 [rcx]",
    "jmp 8f",
    "9:",
    "fxrstor64 [rcx]",
    "8:",
    "mov rcx, [rsp + {rip_offset}]",
    "mov r11, rcx",
    "shr r11, 47",
    "jnz 3f",
    "mov rax, qword ptr gs:[{user_cr3}]",
    "test rax, rax",
    "jz 4f",
    "mov cr3, rax",
    "4:",
    "pop rax",
    "pop rbx",
    "pop rcx",
    "pop rdx",
    "pop rsi",
    "pop rdi",
    "pop rbp",
    "pop r8",
    "pop r9",
    "pop r10",
    "pop r11",
    "pop r12",
    "pop r13",
    "pop r14",
    "pop r15",
    "mov rcx, [rsp]",
    "mov r11, [rsp + 16]",
    "mov rsp, [rsp + 24]",
    "and r11, -0x54001",
    "or r11, 0x200",
    "sysretq",
    "5:",
    "cmp rax, 2",
    "je 6f",
    "cmp rax, 3",
    "je 7f",
    "call syscall_exit",
    "ud2",
    "6:",
    "call syscall_yield",
    "ud2",
    "7:",
    "call syscall_exec",
    "ud2",
    "3:",
    "mov rdi, rcx",
    "call syscall_invalid_rip",
    "ud2",
    kernel_cr3 = const kpti_data::KERNEL_CR3,
    user_cr3 = const kpti_data::USER_CR3,
    user_rsp = const kpti_data::USER_RSP,
    stack_top = const kpti_data::SYSCALL_STACK_TOP,
    rax_slot = const kpti_data::USER_RAX,
    fpu_ptr = const kpti_data::FPU_PTR,
    fpu_mask = const kpti_data::FPU_MASK,
    rip_offset = const 15 * 8,
);

pub fn init(selectors: gdt::Selectors) -> Result<(), &'static str> {
    init_cpu(0, selectors)
}

pub fn init_cpu(index: usize, selectors: gdt::Selectors) -> Result<(), &'static str> {
    if index >= MAX_CPUS {
        return Err("syscall: cpu index is out of range");
    }
    let base = FRAME_ALLOCATOR
        .lock()
        .allocate_contiguous_frames(SYSCALL_STACK_PAGES)
        .ok_or("syscall: cannot allocate the syscall stack")?;
    let base = base as u64;
    let top = base + (SYSCALL_STACK_PAGES * 4096) as u64;
    SYSCALL_STACK_BASE[index].store(base, Ordering::Release);
    SYSCALL_STACK_TOP[index].store(top, Ordering::Release);
    kpti::set_syscall_stack_top(top);
    unsafe {
        Efer::update(|flags| flags.insert(EferFlags::SYSTEM_CALL_EXTENSIONS));
    }
    Star::write(
        selectors.user_code,
        selectors.user_data,
        selectors.kernel_code,
        selectors.kernel_data,
    )?;
    LStar::write(VirtAddr::new(syscall_fast_entry as *const () as u64));
    SFMask::write(
        RFlags::INTERRUPT_FLAG
            | RFlags::DIRECTION_FLAG
            | RFlags::TRAP_FLAG
            | RFlags::ALIGNMENT_CHECK,
    );
    Ok(())
}

#[no_mangle]
pub extern "sysv64" fn syscall_dispatch(frame: *mut UserContext) -> u64 {
    let frame = unsafe { &mut *frame };
    if !is_user_rip(frame.rip) {
        fault::terminate(fault::KIND_GENERAL_PROTECTION, 0, frame.rip, 0);
    }
    match frame.rax {
        SYS_WRITE => {
            frame.rax = sys_write(frame.rdi, frame.rsi, frame.rdx);
            ACTION_RESUME
        }
        SYS_READ => {
            frame.rax = sys_read(frame.rdi, frame.rsi, frame.rdx);
            ACTION_RESUME
        }
        SYS_YIELD => {
            frame.rax = 0;
            save_user_frame(frame);
            *YIELD_CONTEXT[cpu::current()].lock() = Some(*frame);
            ACTION_YIELD
        }
        SYS_UPTIME => {
            frame.rax = timer::uptime_ms();
            ACTION_RESUME
        }
        SYS_OPEN => {
            frame.rax = sys_open(frame.rdi, frame.rsi, frame.rdx);
            ACTION_RESUME
        }
        SYS_LSEEK => {
            frame.rax = sys_lseek(frame.rdi, frame.rsi as i64, frame.rdx);
            ACTION_RESUME
        }
        SYS_CLOSE => {
            frame.rax = sys_close(frame.rdi);
            ACTION_RESUME
        }
        SYS_MMAP => {
            frame.rax = with_interrupts(|| sys_mmap(frame.rdi, frame.rsi, frame.rdx));
            ACTION_RESUME
        }
        SYS_MUNMAP => {
            frame.rax = sys_munmap(frame.rdi, frame.rsi);
            ACTION_RESUME
        }
        SYS_MMAP_FILE => {
            frame.rax = with_interrupts(|| sys_mmap_file(frame.rdi, frame.rsi, frame.rdx));
            ACTION_RESUME
        }
        SYS_MAP_FILL => {
            frame.rax = with_interrupts(|| sys_map_fill(frame.rdi, frame.rsi, frame.rdx, frame.r10));
            ACTION_RESUME
        }
        SYS_BRK => {
            frame.rax = sys_brk(frame.rdi);
            ACTION_RESUME
        }
        SYS_GETCWD => {
            frame.rax = sys_getcwd(frame.rdi, frame.rsi);
            ACTION_RESUME
        }
        SYS_CHDIR => {
            frame.rax = sys_chdir(frame.rdi, frame.rsi);
            ACTION_RESUME
        }
        SYS_READDIR => {
            frame.rax = sys_readdir(frame.rdi, frame.rsi, frame.rdx);
            ACTION_RESUME
        }
        SYS_MKDIR => {
            frame.rax = sys_mkdir(frame.rdi, frame.rsi);
            ACTION_RESUME
        }
        SYS_UNLINK => {
            frame.rax = sys_unlink(frame.rdi, frame.rsi);
            ACTION_RESUME
        }
        SYS_RMDIR => {
            frame.rax = sys_rmdir(frame.rdi, frame.rsi);
            ACTION_RESUME
        }
        SYS_LANG => {
            frame.rax = match current_lang() {
                Lang::En => abi::LANG_EN,
                Lang::Uk => abi::LANG_UK,
            };
            ACTION_RESUME
        }
        SYS_STYLE => {
            if !has_cap(CAP_SYS_TTY_CONFIG) {
                frame.rax = errno(EPERM);
                return ACTION_RESUME;
            }
            frame.rax = match Style::from_u8(frame.rdi as u8) {
                Some(style) => {
                    console::set_style(style);
                    0
                }
                None => errno(EINVAL),
            };
            ACTION_RESUME
        }
        SYS_TERM => {
            frame.rax = match frame.rdi {
                0 => console::columns() as u64,
                1 if has_cap(CAP_SYS_TTY_CONFIG) => {
                    console::request_clear();
                    0
                }
                1 => errno(EPERM),
                2 if has_cap(CAP_SYS_TTY_CONFIG) => match frame.rsi {
                    0 => {
                        console::set_ram_visible(false);
                        0
                    }
                    1 => {
                        console::set_ram_visible(true);
                        1
                    }
                    2 => console::toggle_ram_visible() as u64,
                    _ => errno(EINVAL),
                },
                2 => errno(EPERM),
                _ => errno(EINVAL),
            };
            ACTION_RESUME
        }
        SYS_PROGRESS => {
            if !has_cap(CAP_SYS_TTY_CONFIG) {
                frame.rax = errno(EPERM);
                return ACTION_RESUME;
            }
            console::set_progress(frame.rdi, frame.rsi, frame.rdx);
            frame.rax = 0;
            ACTION_RESUME
        }
        SYS_ARGS => {
            let Some(args) = current_args() else {
                frame.rax = 0;
                return ACTION_RESUME;
            };
            let len = frame.rsi as usize;
            if args.len() > len {
                frame.rax = errno(ENAMETOOLONG);
                return ACTION_RESUME;
            }
            let count = args.len();
            if count == 0 {
                frame.rax = 0;
                return ACTION_RESUME;
            }
            if memory::validate_user(frame.rdi, count, true).is_err() {
                frame.rax = fault();
                return ACTION_RESUME;
            }
            frame.rax = match memory::write_user(frame.rdi, args.as_bytes()) {
                Ok(()) => count as u64,
                Err(_) => fault(),
            };
            ACTION_RESUME
        }
        SYS_PROMPT => {
            if !has_cap(CAP_SYS_TTY_CONFIG) {
                frame.rax = errno(EPERM);
                return ACTION_RESUME;
            }
            let prompt = read_optional_text(frame.rdi, frame.rsi);
            let hint = read_optional_text(frame.rdx, frame.r10);
            frame.rax = match (prompt, hint) {
                (Ok(prompt), Ok(hint)) => {
                    let changed = !console::session_text_is(&prompt, &hint);
                    if prompt.is_empty() && hint.is_empty() {
                        console::set_input_hold(true);
                    }
                    if changed {
                        bootlog::log(&format!(
                            "USER: prompt {} hint {} (busy {})\n",
                            prompt.len(),
                            hint.len(),
                            console::session_busy() as u8
                        ));
                    }
                    console::set_session_text(&prompt, &hint);
                    0
                }
                (Err(code), _) | (_, Err(code)) => code,
            };
            ACTION_RESUME
        }
        SYS_BUSY => {
            if !has_cap(CAP_SYS_TTY_CONFIG) {
                frame.rax = errno(EPERM);
                return ACTION_RESUME;
            }
            let busy = frame.rdi != 0;
            if busy != console::session_busy() {
                bootlog::log(&format!("USER: busy {}\n", busy as u8));
            }
            if busy && !console::session_busy() {
                console::clear_progress();
            }
            console::set_session_busy(busy);
            frame.rax = 0;
            ACTION_RESUME
        }
        SYS_CANCEL => {
            frame.rax = console::take_session_cancel() as u64;
            ACTION_RESUME
        }
        SYS_SAVELOG => {
            if !has_cap(CAP_SYS_MOUNT) {
                frame.rax = errno(EPERM);
                return ACTION_RESUME;
            }
            frame.rax = match crate::kernel::fs::shared() {
                Some(vfs) => match crate::kernel::diagnostics::save_log(vfs) {
                    Ok(()) => 0,
                    Err(error) => file::fs_errno(error),
                },
                None => errno(ENODEV),
            };
            ACTION_RESUME
        }
        SYS_RESERVE => {
            frame.rax = match file::reserve(frame.rdi, frame.rsi) {
                Ok(()) => 0,
                Err(code) => errno(code),
            };
            ACTION_RESUME
        }
        SYS_AVAIL => {
            let free = FRAME_ALLOCATOR.lock().stats().free as u64;
            frame.rax = free.saturating_mul(PAGE_SIZE as u64);
            ACTION_RESUME
        }
        SYS_SET_LANG => {
            if !has_cap(CAP_SYS_TTY_CONFIG) {
                frame.rax = errno(EPERM);
                return ACTION_RESUME;
            }
            frame.rax = match frame.rdi {
                abi::LANG_EN => {
                    set_lang(Lang::En);
                    0
                }
                abi::LANG_UK => {
                    set_lang(Lang::Uk);
                    0
                }
                _ => errno(EINVAL),
            };
            ACTION_RESUME
        }
        SYS_THEME => {
            if frame.rdi == 0 {
                frame.rax = crate::kernel::terminal::theme::active_kind().id();
                return ACTION_RESUME;
            }
            if frame.rdi != 1 {
                frame.rax = errno(EINVAL);
                return ACTION_RESUME;
            }
            if !has_cap(CAP_SYS_TTY_CONFIG) {
                frame.rax = errno(EPERM);
                return ACTION_RESUME;
            }
            frame.rax = match mindos_common::theme::ThemeKind::from_id(frame.rsi) {
                Some(kind) => {
                    crate::kernel::terminal::theme::set_kind(kind);
                    0
                }
                None => errno(EINVAL),
            };
            ACTION_RESUME
        }
        SYS_REBOOT => {
            frame.rax = if has_cap(CAP_SYS_BOOT) {
                sys_reboot(frame.rdi)
            } else {
                errno(EPERM)
            };
            ACTION_RESUME
        }
        SYS_KEYS => {
            frame.rax = sys_keys(frame.rdi, frame.rsi);
            ACTION_RESUME
        }
        SYS_BUILD => {
            frame.rax = sys_build(frame.rdi, frame.rsi);
            ACTION_RESUME
        }
        SYS_INFO => {
            frame.rax = sys_info(frame.rdi, frame.rsi, frame.rdx);
            ACTION_RESUME
        }
        SYS_DRIVE => {
            frame.rax = if has_cap(CAP_SYS_MOUNT) {
                sys_drive(frame.rdi, frame.rsi, frame.rdx, frame.r10)
            } else {
                errno(EPERM)
            };
            ACTION_RESUME
        }
        SYS_EXEC => match read_path(frame.rdi, frame.rsi) {
            Ok(path) => {
                save_user_frame(frame);
                *EXEC_REQUEST[cpu::current()].lock() = Some((*frame, path));
                ACTION_EXEC
            }
            Err(code) => {
                frame.rax = code;
                ACTION_RESUME
            }
        },
        SYS_SPAWN => match read_path(frame.rdi, frame.rsi) {
            Ok(path) => {
                let args = if frame.r10 == 0 {
                    Ok(String::new())
                } else {
                    read_path(frame.rdx, frame.r10)
                };
                match args {
                    Ok(args) => {
                        save_user_frame(frame);
                        *SPAWN_REQUEST[cpu::current()].lock() = Some((*frame, path, args));
                        ACTION_YIELD
                    }
                    Err(code) => {
                        frame.rax = code;
                        ACTION_RESUME
                    }
                }
            }
            Err(code) => {
                frame.rax = code;
                ACTION_RESUME
            }
        },
        SYS_WAIT => {
            let target = match frame.rdi {
                0 => None,
                pid if pid <= u32::MAX as u64 => Some(pid as u32),
                _ => {
                    frame.rax = errno(EINVAL);
                    return ACTION_RESUME;
                }
            };
            save_user_frame(frame);
            *WAIT_REQUEST[cpu::current()].lock() = Some((*frame, target));
            ACTION_YIELD
        }
        SYS_EDIT => match read_path(frame.rdi, frame.rsi) {
            Ok(path) => {
                save_user_frame(frame);
                *EDIT_REQUEST[cpu::current()].lock() = Some((*frame, path));
                ACTION_YIELD
            }
            Err(code) => {
                frame.rax = code;
                ACTION_RESUME
            }
        },
        SYS_PAGER => match read_path(frame.rdi, frame.rsi) {
            Ok(path) => {
                save_user_frame(frame);
                *PAGER_REQUEST[cpu::current()].lock() = Some((*frame, path));
                ACTION_YIELD
            }
            Err(code) => {
                frame.rax = code;
                ACTION_RESUME
            }
        },
        SYS_GETPID => {
            frame.rax = current_pid();
            ACTION_RESUME
        }
        SYS_CAP_DROP => {
            let mut current = caps();
            frame.rax = if current.drop_bits(frame.rdi) {
                set_caps(current);
                0
            } else {
                errno(EINVAL)
            };
            ACTION_RESUME
        }
        SYS_CAP_GET => {
            frame.rax = caps().bits();
            ACTION_RESUME
        }
        SYS_EXIT => {
            EXIT_CODE[cpu::current()].store(frame.rdi, Ordering::Release);
            EXITED[cpu::current()].store(true, Ordering::Release);
            ACTION_EXIT
        }
        _ => {
            frame.rax = errno(ENOSYS);
            ACTION_RESUME
        }
    }
}

fn save_user_frame(frame: &mut UserContext) {
    if let Some(selectors) = gdt::selectors() {
        frame.cs = selectors.user_code.0 as u64;
        frame.ss = selectors.user_data.0 as u64;
    }
}

fn fault() -> u64 {
    FAULT_COUNT.fetch_add(1, Ordering::Relaxed);
    errno(EFAULT)
}

fn sys_write(fd: u64, pointer: u64, len: u64) -> u64 {
    if fd != 1 && fd != 2 {
        return sys_write_file(fd, pointer, len);
    }
    let len = core::cmp::min(len, MAX_WRITE);
    if len == 0 {
        return 0;
    }
    if memory::validate_user(pointer, len as usize, false).is_err() {
        return fault();
    }
    let mut buffer = [0u8; IO_CHUNK];
    let mut total = 0u64;
    while total < len {
        let Some(address) = pointer.checked_add(total) else {
            return if total == 0 { fault() } else { total };
        };
        let chunk = core::cmp::min(IO_CHUNK as u64, len - total) as usize;
        if memory::read_user(address, &mut buffer[..chunk]).is_err() {
            return if total == 0 { fault() } else { total };
        }
        let accepted = console::write(&buffer[..chunk]);
        total += accepted as u64;
        if accepted < chunk {
            break;
        }
    }
    WRITE_BYTES.fetch_add(total, Ordering::Relaxed);
    total
}

fn sys_read(fd: u64, pointer: u64, len: u64) -> u64 {
    if fd != 0 {
        return sys_read_file(fd, pointer, len);
    }
    let len = core::cmp::min(len, IO_CHUNK as u64);
    if len == 0 {
        return 0;
    }
    if memory::validate_user(pointer, len as usize, true).is_err() {
        return fault();
    }
    let mut buffer = [0u8; IO_CHUNK];
    let chunk = len as usize;
    if console::input_hold() {
        console::set_input_hold(false);
    }
    let count = input::read_line(&mut buffer[..chunk]);
    if count == 0 {
        return 0;
    }
    note_read_line(count);
    match memory::write_user(pointer, &buffer[..count]) {
        Ok(()) => {
            READ_BYTES.fetch_add(count as u64, Ordering::Relaxed);
            count as u64
        }
        Err(_) => fault(),
    }
}

fn note_read_line(count: usize) {
    use core::sync::atomic::{AtomicU32, Ordering};
    static LINES: AtomicU32 = AtomicU32::new(0);
    let index = LINES.fetch_add(1, Ordering::Relaxed);
    if index < 8 {
        bootlog::log(&format!(
            "USER: read line {} ({} byte(s))\n",
            index + 1,
            count
        ));
    }
}

fn sys_write_file(fd: u64, pointer: u64, len: u64) -> u64 {
    let len = core::cmp::min(len, MAX_WRITE);
    if len == 0 {
        return 0;
    }
    if memory::validate_user(pointer, len as usize, false).is_err() {
        return fault();
    }
    let chunk = core::cmp::min(len, FILE_CHUNK as u64) as usize;
    let mut buffer = vec![0u8; chunk];
    let mut total = 0u64;
    while total < len {
        let Some(address) = pointer.checked_add(total) else {
            return if total == 0 { fault() } else { total };
        };
        let chunk = core::cmp::min(chunk as u64, len - total) as usize;
        if memory::read_user(address, &mut buffer[..chunk]).is_err() {
            return if total == 0 { fault() } else { total };
        }
        match file::write(fd, &buffer[..chunk]) {
            Ok(count) => {
                total += count as u64;
                if count < chunk {
                    break;
                }
            }
            Err(code) => return if total == 0 { errno(code) } else { total },
        }
    }
    WRITE_BYTES.fetch_add(total, Ordering::Relaxed);
    total
}

fn sys_read_file(fd: u64, pointer: u64, len: u64) -> u64 {
    let len = core::cmp::min(len, FILE_CHUNK as u64);
    if len == 0 {
        return 0;
    }
    if memory::validate_user(pointer, len as usize, true).is_err() {
        return fault();
    }
    let mut buffer = vec![0u8; len as usize];
    let count = match file::read(fd, &mut buffer[..len as usize]) {
        Ok(count) => count,
        Err(code) => return errno(code),
    };
    if count == 0 {
        return 0;
    }
    match memory::write_user(pointer, &buffer[..count]) {
        Ok(()) => {
            READ_BYTES.fetch_add(count as u64, Ordering::Relaxed);
            count as u64
        }
        Err(_) => fault(),
    }
}

fn sys_open(pointer: u64, len: u64, flags: u64) -> u64 {
    match read_path(pointer, len) {
        Ok(path) => match file::open(&path, flags) {
            Ok(fd) => fd,
            Err(code) => errno(code),
        },
        Err(code) => code,
    }
}

fn sys_close(fd: u64) -> u64 {
    match file::close(fd) {
        Ok(()) => 0,
        Err(code) => errno(code),
    }
}

fn sys_lseek(fd: u64, offset: i64, whence: u64) -> u64 {
    match file::seek(fd, offset, whence) {
        Ok(position) => position,
        Err(code) => errno(code),
    }
}

fn with_interrupts<R>(f: impl FnOnce() -> R) -> R {
    let enabled = interrupts::are_enabled();
    if !enabled {
        interrupts::enable();
    }
    let result = f();
    if !enabled {
        interrupts::disable();
    }
    result
}

fn sys_mmap(hint: u64, len: u64, prot: u64) -> u64 {
    if !abi::mapping_protection_valid(prot) {
        return errno(EINVAL);
    }
    let writable = abi::writable_mapping(prot);
    let executable = abi::executable_mapping(prot);
    match mem::with(|memory| memory.mmap(hint, len, writable, executable)) {
        Some(Ok(addr)) => addr,
        Some(Err(code)) => errno(code),
        None => errno(ENOMEM),
    }
}

fn sys_munmap(addr: u64, len: u64) -> u64 {
    match mem::with(|memory| memory.munmap(addr, len)) {
        Some(Ok(())) => 0,
        Some(Err(code)) => errno(code),
        None => errno(ENOMEM),
    }
}

fn sys_mmap_file(fd: u64, offset: u64, len: u64) -> u64 {
    match mmap_file(fd, offset, len) {
        Ok(addr) => addr,
        Err(code) => errno(code),
    }
}

fn mmap_file(fd: u64, offset: u64, len: u64) -> Result<u64, u64> {
    if len == 0 || offset % PAGE_SIZE != 0 {
        return Err(EINVAL);
    }
    let size = file::read_size(fd)?;
    let end = offset.checked_add(len).ok_or(EINVAL)?;
    if end > size {
        return Err(EINVAL);
    }
    match mem::with(|memory| memory.reserve_file(len)) {
        Some(Ok(addr)) => Ok(addr),
        Some(Err(code)) => Err(code),
        None => Err(ENOMEM),
    }
}

fn sys_map_fill(fd: u64, offset: u64, addr: u64, len: u64) -> u64 {
    match map_fill(fd, offset, addr, len) {
        Ok(count) => count,
        Err(code) => errno(code),
    }
}

fn map_fill(fd: u64, offset: u64, addr: u64, len: u64) -> Result<u64, u64> {
    const MAX: u64 = 4 * 1024 * 1024;
    if len == 0 || addr % PAGE_SIZE != 0 {
        return Err(EINVAL);
    }
    let take = len.min(MAX);
    let size = file::read_size(fd)?;
    let end = offset.checked_add(take).ok_or(EINVAL)?;
    if end > size {
        return Err(EINVAL);
    }
    let mut buffer = alloc::vec![0u8; 64 * 1024];
    let mut done = 0u64;
    while done < take {
        let chunk = (take - done).min(buffer.len() as u64) as usize;
        let count = file::read_at(fd, offset + done, &mut buffer[..chunk])?;
        if count == 0 {
            return Err(EIO);
        }
        match mem::with(|memory| memory.fill_file_pages(addr + done, &buffer[..count])) {
            Some(Ok(())) => {}
            Some(Err(code)) => return Err(code),
            None => return Err(ENODEV),
        }
        done += count as u64;
    }
    Ok(take)
}

fn sys_brk(addr: u64) -> u64 {
    match mem::with(|memory| memory.set_brk(addr)) {
        Some(Ok(value)) => value,
        Some(Err(code)) => errno(code),
        None => errno(ENOMEM),
    }
}

fn read_optional_text(pointer: u64, len: u64) -> Result<String, u64> {
    if len == 0 {
        return Ok(String::new());
    }
    read_path(pointer, len)
}

fn read_path(pointer: u64, len: u64) -> Result<String, u64> {
    if len == 0 {
        return Err(errno(EINVAL));
    }
    if len > config::PATH_LIMIT as u64 {
        return Err(errno(ENAMETOOLONG));
    }
    let mut buffer = [0u8; config::PATH_LIMIT];
    let length = len as usize;
    if memory::read_user(pointer, &mut buffer[..length]).is_err() {
        return Err(fault());
    }
    match abi::path_text(&buffer[..length]) {
        Some(path) => Ok(String::from(path)),
        None => Err(errno(EINVAL)),
    }
}

fn sys_getcwd(pointer: u64, len: u64) -> u64 {
    let Some(path) = fsops::getcwd() else {
        return errno(ENOMEM);
    };
    let bytes = path.as_bytes();
    if bytes.len() > len as usize {
        return errno(ERANGE);
    }
    if bytes.is_empty() {
        return 0;
    }
    match memory::write_user(pointer, bytes) {
        Ok(()) => bytes.len() as u64,
        Err(_) => fault(),
    }
}

fn sys_chdir(pointer: u64, len: u64) -> u64 {
    match read_path(pointer, len) {
        Ok(path) => match fsops::chdir(&path) {
            Ok(()) => 0,
            Err(code) => errno(code),
        },
        Err(code) => code,
    }
}

fn sys_readdir(fd: u64, pointer: u64, len: u64) -> u64 {
    if len == 0 {
        return errno(EINVAL);
    }
    let length = core::cmp::min(len, config::DIRENT_MAX as u64) as usize;
    if memory::validate_user(pointer, length, true).is_err() {
        return fault();
    }
    let mut buffer = [0u8; config::DIRENT_MAX];
    let count = match file::readdir(fd, &mut buffer[..length]) {
        Ok(count) => count,
        Err(code) => return errno(code),
    };
    if count == 0 {
        return 0;
    }
    match memory::write_user(pointer, &buffer[..count]) {
        Ok(()) => count as u64,
        Err(_) => fault(),
    }
}

fn sys_mkdir(pointer: u64, len: u64) -> u64 {
    match read_path(pointer, len) {
        Ok(path) => match fsops::mkdir(&path) {
            Ok(()) => 0,
            Err(code) => errno(code),
        },
        Err(code) => code,
    }
}

fn sys_unlink(pointer: u64, len: u64) -> u64 {
    match read_path(pointer, len) {
        Ok(path) => match fsops::unlink(&path) {
            Ok(()) => 0,
            Err(code) => errno(code),
        },
        Err(code) => code,
    }
}

fn sys_rmdir(pointer: u64, len: u64) -> u64 {
    match read_path(pointer, len) {
        Ok(path) => match fsops::rmdir(&path) {
            Ok(()) => 0,
            Err(code) => errno(code),
        },
        Err(code) => code,
    }
}

fn report_length(len: u64) -> Result<usize, u64> {
    if len == 0 {
        return Err(errno(EINVAL));
    }
    Ok(core::cmp::min(len, INFO_MAX) as usize)
}

fn write_report(pointer: u64, bytes: &[u8]) -> u64 {
    if bytes.is_empty() {
        return 0;
    }
    match memory::write_user(pointer, bytes) {
        Ok(()) => bytes.len() as u64,
        Err(_) => fault(),
    }
}

fn sys_info(op: u64, pointer: u64, len: u64) -> u64 {
    if !matches!(op, abi::INFO_DRIVES | abi::INFO_MEM | abi::INFO_CPU) {
        return errno(EINVAL);
    }
    let length = match report_length(len) {
        Ok(length) => length,
        Err(code) => return code,
    };
    if memory::validate_user(pointer, length, true).is_err() {
        return fault();
    }
    let Some(report) = file::with_fs_vfs(|vfs, context| {
        let mut buffer = vec![0u8; length];
        sysinfo::info_report(op, vfs, context, &mut buffer).map(|count| (buffer, count))
    }) else {
        return errno(ENODEV);
    };
    match report {
        Some((buffer, count)) => write_report(pointer, &buffer[..count]),
        None => errno(ERANGE),
    }
}

fn sys_drive(id: u64, partition: u64, pointer: u64, len: u64) -> u64 {
    if id > u8::MAX as u64 {
        return errno(EINVAL);
    }
    let number = if partition == NO_PARTITION {
        None
    } else if partition <= u32::MAX as u64 {
        Some(partition as u32)
    } else {
        return errno(EINVAL);
    };
    let length = match report_length(len) {
        Ok(length) => length,
        Err(code) => return code,
    };
    if memory::validate_user(pointer, length, true).is_err() {
        return fault();
    }
    let mut buffer = vec![0u8; length];
    let Some(report) = fsops::drive(id as u8, number, &mut buffer) else {
        return errno(ENODEV);
    };
    match report {
        Some(count) => write_report(pointer, &buffer[..count]),
        None => errno(ERANGE),
    }
}

fn sys_reboot(mode: u64) -> u64 {
    match mode {
        0 => {
            if reboot::request() {
                0
            } else {
                errno(EBUSY)
            }
        }
        1 => {
            if reboot::request_recovery() {
                0
            } else {
                errno(EBUSY)
            }
        }
        2 => {
            if reboot::request_shutdown() {
                0
            } else {
                errno(EBUSY)
            }
        }
        _ => errno(EINVAL),
    }
}

fn sys_keys(mode: u64, layout: u64) -> u64 {
    match mode {
        0 => keymap::layout() as u64,
        1 => {
            if !has_cap(CAP_SYS_TTY_CONFIG) {
                return errno(EPERM);
            }
            let target = match layout {
                0 => KeyboardLayout::En,
                1 => KeyboardLayout::Uk,
                _ => return errno(EINVAL),
            };
            keymap::set_layout(target);
            0
        }
        _ => errno(EINVAL),
    }
}

fn sys_build(pointer: u64, len: u64) -> u64 {
    let text = format!("{}\n{}", buildinfo::VERSION, buildinfo::STAMP);
    let bytes = text.as_bytes();
    if bytes.len() > len as usize {
        return errno(ERANGE);
    }
    if bytes.is_empty() {
        return 0;
    }
    match memory::write_user(pointer, bytes) {
        Ok(()) => bytes.len() as u64,
        Err(_) => fault(),
    }
}

#[no_mangle]
pub extern "sysv64" fn syscall_exit() -> ! {
    EXITED[cpu::current()].store(true, Ordering::Release);
    let kernel_data = gdt::selectors().map_or(0, |selectors| selectors.kernel_data.0 as u64);
    unsafe { entry::return_to_kernel(kernel_data) }
}

#[no_mangle]
pub extern "sysv64" fn syscall_yield() -> ! {
    let kernel_data = gdt::selectors().map_or(0, |selectors| selectors.kernel_data.0 as u64);
    unsafe { entry::return_to_kernel(kernel_data) }
}

#[no_mangle]
pub extern "sysv64" fn syscall_exec() -> ! {
    let kernel_data = gdt::selectors().map_or(0, |selectors| selectors.kernel_data.0 as u64);
    unsafe { entry::return_to_kernel(kernel_data) }
}

#[no_mangle]
pub extern "sysv64" fn syscall_invalid_rip(rip: u64) -> ! {
    fault::terminate(fault::KIND_GENERAL_PROTECTION, 0, rip, 0)
}

pub fn take_yield() -> Option<UserContext> {
    YIELD_CONTEXT[cpu::current()].lock().take()
}

pub fn set_yield(context: UserContext) {
    *YIELD_CONTEXT[cpu::current()].lock() = Some(context);
}

pub fn take_spawn() -> Option<(UserContext, String, String)> {
    SPAWN_REQUEST[cpu::current()].lock().take()
}

pub fn take_wait() -> Option<(UserContext, Option<u32>)> {
    WAIT_REQUEST[cpu::current()].lock().take()
}

pub fn take_edit() -> Option<(UserContext, String)> {
    EDIT_REQUEST[cpu::current()].lock().take()
}

pub fn take_pager() -> Option<(UserContext, String)> {
    PAGER_REQUEST[cpu::current()].lock().take()
}

pub fn set_current_pid(pid: u32) {
    CURRENT_PID[cpu::current()].store(pid as u64, Ordering::Release);
}

pub fn set_caps(caps: CapSet) {
    CAPS[cpu::current()].store(caps.bits(), Ordering::Release);
}

pub fn caps() -> CapSet {
    CapSet::from_bits(CAPS[cpu::current()].load(Ordering::Acquire))
}

pub fn set_args(args: &str) {
    let index = cpu::current();
    ARGS_PTR[index].store(args.as_ptr() as u64, Ordering::Release);
    ARGS_LEN[index].store(args.len() as u64, Ordering::Release);
}

fn current_args() -> Option<&'static str> {
    let index = cpu::current();
    let len = ARGS_LEN[index].load(Ordering::Acquire) as usize;
    if len == 0 {
        return None;
    }
    let pointer = ARGS_PTR[index].load(Ordering::Acquire) as *const u8;
    Some(unsafe { core::str::from_utf8_unchecked(core::slice::from_raw_parts(pointer, len)) })
}

fn has_cap(capability: u64) -> bool {
    caps().contains(capability)
}

pub fn current_pid() -> u64 {
    CURRENT_PID[cpu::current()].load(Ordering::Acquire)
}

pub fn take_exec() -> Option<(UserContext, String)> {
    EXEC_REQUEST[cpu::current()].lock().take()
}

pub fn take_exit() -> Option<u64> {
    let index = cpu::current();
    if EXITED[index].swap(false, Ordering::AcqRel) {
        Some(EXIT_CODE[index].load(Ordering::Acquire))
    } else {
        None
    }
}

pub fn install(table: &mut InterruptDescriptorTable) {
    unsafe {
        table[SYSCALL_VECTOR]
            .set_handler_addr(VirtAddr::new(syscall_entry as *const () as usize as u64))
            .set_privilege_level(PrivilegeLevel::Ring3);
    }
}

pub fn ready() -> bool {
    SYSCALL_STACK_TOP[cpu::current()].load(Ordering::Acquire) != 0
}

pub fn stack_range(index: usize) -> Option<(u64, usize)> {
    let base = SYSCALL_STACK_BASE.get(index)?.load(Ordering::Acquire);
    if base == 0 {
        None
    } else {
        Some((base, SYSCALL_STACK_PAGES))
    }
}

pub fn exit_code() -> u64 {
    EXIT_CODE[cpu::current()].load(Ordering::Acquire)
}

pub fn wrote_bytes() -> u64 {
    WRITE_BYTES.load(Ordering::Acquire)
}

pub fn read_bytes() -> u64 {
    READ_BYTES.load(Ordering::Acquire)
}

pub fn faults() -> u64 {
    FAULT_COUNT.load(Ordering::Acquire)
}

pub fn reset() {
    let index = cpu::current();
    EXIT_CODE[index].store(0, Ordering::Release);
    WRITE_BYTES.store(0, Ordering::Release);
    READ_BYTES.store(0, Ordering::Release);
    FAULT_COUNT.store(0, Ordering::Release);
    EXITED[index].store(false, Ordering::Release);
    ARGS_PTR[index].store(0, Ordering::Release);
    ARGS_LEN[index].store(0, Ordering::Release);
    *YIELD_CONTEXT[index].lock() = None;
    *EXEC_REQUEST[index].lock() = None;
    *SPAWN_REQUEST[index].lock() = None;
    *WAIT_REQUEST[index].lock() = None;
    *EDIT_REQUEST[index].lock() = None;
    *PAGER_REQUEST[index].lock() = None;
}
