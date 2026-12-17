use core::arch::global_asm;
use core::sync::atomic::{AtomicU64, Ordering};

use super::context::UserContext;
use crate::kernel::cpu::{self, MAX_CPUS};
use crate::kernel::fpu::{self, FpuState};
use crate::kernel::memory::paging::kpti;
use crate::kernel::memory::FRAME_ALLOCATOR;

static KERNEL_RSP: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static KERNEL_RFLAGS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static IRET_STACK_BASE: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

const IRET_STACK_PAGES: usize = 4;

global_asm!(
    ".global user_resume",
    "user_resume:",
    "push rbx",
    "push rbp",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov [rsi], rsp",
    "pushfq",
    "pop qword ptr [rdx]",
    "cli",
    "mov ax, word ptr [rdi + {cs}]",
    "mov ds, ax",
    "mov es, ax",
    "mov rsp, qword ptr gs:[{iret_stack}]",
    "push qword ptr [rdi + {ss}]",
    "push qword ptr [rdi + {rsp}]",
    "push qword ptr [rdi + {rflags}]",
    "push qword ptr [rdi + {cs}]",
    "push qword ptr [rdi + {rip}]",
    "push qword ptr [rdi + {r15}]",
    "push qword ptr [rdi + {r14}]",
    "push qword ptr [rdi + {r13}]",
    "push qword ptr [rdi + {r12}]",
    "push qword ptr [rdi + {r11}]",
    "push qword ptr [rdi + {r10}]",
    "push qword ptr [rdi + {r9}]",
    "push qword ptr [rdi + {r8}]",
    "push qword ptr [rdi + {rbp}]",
    "push qword ptr [rdi + {rdi}]",
    "push qword ptr [rdi + {rsi}]",
    "push qword ptr [rdi + {rdx}]",
    "push qword ptr [rdi + {rcx}]",
    "push qword ptr [rdi + {rbx}]",
    "push qword ptr [rdi + {rax}]",
    "mov rcx, qword ptr gs:[{fpu_ptr}]",
    "test rcx, rcx",
    "jz 4f",
    "mov eax, dword ptr gs:[{fpu_mask}]",
    "test eax, eax",
    "jz 5f",
    "xor edx, edx",
    "xrstor64 [rcx]",
    "jmp 4f",
    "5:",
    "fxrstor64 [rcx]",
    "4:",
    "mov rax, qword ptr gs:[{user_cr3}]",
    "test rax, rax",
    "jz 1f",
    "mov cr3, rax",
    "1:",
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
    ".global user_return",
    "user_return:",
    "mov rsp, rdi",
    "mov ds, si",
    "mov es, si",
    "mov ss, si",
    "push rdx",
    "popfq",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop rbp",
    "pop rbx",
    "ret",
    iret_stack = const crate::kernel::memory::paging::layout::kpti_data::IRET_STACK_TOP,
    user_cr3 = const crate::kernel::memory::paging::layout::kpti_data::USER_CR3,
    fpu_ptr = const crate::kernel::memory::paging::layout::kpti_data::FPU_PTR,
    fpu_mask = const crate::kernel::memory::paging::layout::kpti_data::FPU_MASK,
    rax = const core::mem::offset_of!(UserContext, rax),
    rbx = const core::mem::offset_of!(UserContext, rbx),
    rcx = const core::mem::offset_of!(UserContext, rcx),
    rdx = const core::mem::offset_of!(UserContext, rdx),
    rsi = const core::mem::offset_of!(UserContext, rsi),
    rdi = const core::mem::offset_of!(UserContext, rdi),
    rbp = const core::mem::offset_of!(UserContext, rbp),
    r8 = const core::mem::offset_of!(UserContext, r8),
    r9 = const core::mem::offset_of!(UserContext, r9),
    r10 = const core::mem::offset_of!(UserContext, r10),
    r11 = const core::mem::offset_of!(UserContext, r11),
    r12 = const core::mem::offset_of!(UserContext, r12),
    r13 = const core::mem::offset_of!(UserContext, r13),
    r14 = const core::mem::offset_of!(UserContext, r14),
    r15 = const core::mem::offset_of!(UserContext, r15),
    rip = const core::mem::offset_of!(UserContext, rip),
    cs = const core::mem::offset_of!(UserContext, cs),
    rflags = const core::mem::offset_of!(UserContext, rflags),
    rsp = const core::mem::offset_of!(UserContext, rsp),
    ss = const core::mem::offset_of!(UserContext, ss),
);

extern "sysv64" {
    fn user_resume(context: *const UserContext, kernel_rsp: *mut u64, kernel_rflags: *mut u64);
    fn user_return(kernel_rsp: u64, kernel_data: u64, kernel_rflags: u64) -> !;
}

pub fn init() -> Result<(), &'static str> {
    init_cpu(0)
}

pub fn init_cpu(index: usize) -> Result<(), &'static str> {
    if index >= MAX_CPUS {
        return Err("entry: cpu index is out of range");
    }
    let base = FRAME_ALLOCATOR
        .lock()
        .allocate_contiguous_frames(IRET_STACK_PAGES)
        .ok_or("entry: cannot allocate the iret stack")?;
    let base = base as u64;
    let top = base + (IRET_STACK_PAGES * 4096) as u64;
    IRET_STACK_BASE[index].store(base, Ordering::Release);
    kpti::set_iret_stack_top(top);
    Ok(())
}

pub fn stack_range(index: usize) -> Option<(u64, usize)> {
    let base = IRET_STACK_BASE.get(index)?.load(Ordering::Acquire);
    if base == 0 {
        None
    } else {
        Some((base, IRET_STACK_PAGES))
    }
}

pub fn resume(context: &UserContext, state: &FpuState) {
    let index = cpu::current();
    let rsp = KERNEL_RSP[index].as_ptr();
    let rflags = KERNEL_RFLAGS[index].as_ptr();
    fpu::bind_current(state);
    unsafe {
        user_resume(context, rsp, rflags);
    }
}

pub fn kernel_rsp() -> u64 {
    KERNEL_RSP[cpu::current()].load(Ordering::Acquire)
}

pub fn kernel_rflags() -> u64 {
    KERNEL_RFLAGS[cpu::current()].load(Ordering::Acquire)
}

pub unsafe fn return_to_kernel(kernel_data: u64) -> ! {
    user_return(kernel_rsp(), kernel_data, kernel_rflags())
}
