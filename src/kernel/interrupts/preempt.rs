use alloc::format;
use core::arch::global_asm;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::{apic, dispatch, idt};
use crate::kernel::cpu::{self, MAX_CPUS};
use crate::kernel::interrupts::gdt;
use crate::kernel::memory::paging::layout::kpti_data;
use crate::kernel::user::config;
use crate::kernel::user::context::UserContext;
use crate::kernel::user::entry;
use crate::kernel::user::syscall;
use crate::kernel::utils::{bootlog, timer};

const RING_MASK: u64 = 3;
const RING_USER: u64 = 3;

static QUANTUM: [AtomicU64; MAX_CPUS] =
    [const { AtomicU64::new(config::SCHED_QUANTUM_TICKS) }; MAX_CPUS];
static REPORTED: AtomicBool = AtomicBool::new(false);

#[repr(C)]
pub(crate) struct FramePrefix {
    registers: [u64; 15],
    rip: u64,
    cs: u64,
}

const _: () = assert!(
    core::mem::offset_of!(FramePrefix, cs) == core::mem::offset_of!(UserContext, cs)
);
const _: () = assert!(
    core::mem::size_of::<FramePrefix>() == core::mem::offset_of!(UserContext, rflags)
);

global_asm!(
    ".global preempt_timer",
    "preempt_timer:",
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
    "push rax",
    "mov rcx, qword ptr gs:[{fpu_scratch}]",
    "test rcx, rcx",
    "jz 3f",
    "mov eax, dword ptr gs:[{fpu_mask}]",
    "test eax, eax",
    "jz 5f",
    "xor edx, edx",
    "xsave64 [rcx]",
    "jmp 3f",
    "5:",
    "fxsave64 [rcx]",
    "3:",
    "mov rax, qword ptr gs:[{kernel_cr3}]",
    "mov rdx, cr3",
    "cmp rax, rdx",
    "je 1f",
    "test rax, rax",
    "jz 1f",
    "mov cr3, rax",
    "1:",
    "mov rdi, rsp",
    "call preempt_dispatch",
    "mov r8, rax",
    "mov rcx, qword ptr gs:[{fpu_scratch}]",
    "test rcx, rcx",
    "jz 4f",
    "mov eax, dword ptr gs:[{fpu_mask}]",
    "test eax, eax",
    "jz 6f",
    "xor edx, edx",
    "xrstor64 [rcx]",
    "jmp 4f",
    "6:",
    "fxrstor64 [rcx]",
    "4:",
    "mov rax, r8",
    "test rax, rax",
    "jz 2f",
    "mov rax, qword ptr gs:[{user_cr3}]",
    "test rax, rax",
    "jz 2f",
    "mov cr3, rax",
    "2:",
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
    kernel_cr3 = const kpti_data::KERNEL_CR3,
    user_cr3 = const kpti_data::USER_CR3,
    fpu_mask = const kpti_data::FPU_MASK,
    fpu_scratch = const kpti_data::FPU_SCRATCH_PTR,
);

extern "sysv64" {
    fn preempt_timer();
}

pub fn install() -> bool {
    let address = preempt_timer as *const () as u64;
    if !dispatch::register_address(apic::TIMER_VECTOR, "apic-timer", address) {
        return false;
    }
    idt::install(apic::TIMER_VECTOR);
    true
}

#[no_mangle]
pub(crate) extern "sysv64" fn preempt_dispatch(frame: *const FramePrefix) -> u64 {
    let index = cpu::current();
    {
        let _guard = dispatch::enter(dispatch::CLASS_TIMER);
        if index == 0 {
            timer::tick();
        }
        apic::end_of_interrupt();
    }
    let Some(prefix) = (unsafe { frame.as_ref() }) else {
        return 0;
    };
    if (prefix.cs & RING_MASK) != RING_USER {
        return 0;
    }
    if QUANTUM[index].fetch_sub(1, Ordering::Relaxed) > 1 {
        return 1;
    }
    QUANTUM[index].store(config::SCHED_QUANTUM_TICKS, Ordering::Relaxed);
    if !REPORTED.swap(true, Ordering::Relaxed) {
        bootlog::log(&format!("USER: timer preemption at RIP {:#x}\n", prefix.rip));
    }
    let context = unsafe { core::ptr::read(frame.cast::<UserContext>()) };
    crate::kernel::fpu::commit_scratch();
    syscall::set_yield(context);
    let kernel_data = gdt::selectors().map_or(0, |selectors| selectors.kernel_data.0 as u64);
    unsafe { entry::return_to_kernel(kernel_data) }
}

pub fn reset_quantum() {
    QUANTUM[cpu::current()].store(config::SCHED_QUANTUM_TICKS, Ordering::Relaxed);
}
