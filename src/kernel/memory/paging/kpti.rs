use super::layout::kpti_data;
use crate::kernel::cpu;
use x86_64::registers::control::{Cr3, Cr3Flags};
use x86_64::structures::paging::PhysFrame;
use x86_64::PhysAddr;

const _: () = assert!(kpti_data::SIZE == 1152);

fn read(offset: usize) -> u64 {
    let value: u64;
    unsafe {
        core::arch::asm!(
            "mov {}, gs:[{}]",
            out(reg) value,
            in(reg) offset,
            options(nostack, preserves_flags)
        );
    }
    value
}

fn write(offset: usize, value: u64) {
    unsafe {
        core::arch::asm!(
            "mov gs:[{}], {}",
            in(reg) offset,
            in(reg) value,
            options(nostack, preserves_flags)
        );
    }
}

pub fn initialize(kernel_cr3: u64) {
    cpu::bind_gs(0);
    initialize_current(0, kernel_cr3);
}

pub fn initialize_current(index: usize, kernel_cr3: u64) {
    write(kpti_data::CPU, index as u64);
    write(kpti_data::KERNEL_CR3, kernel_cr3);
    write(kpti_data::USER_CR3, 0);
    write(kpti_data::SYSCALL_STACK_TOP, 0);
    write(kpti_data::USER_RSP, 0);
    write(kpti_data::USER_RFLAGS, 0);
    write(kpti_data::IRET_STACK_TOP, 0);
    write(kpti_data::ACTIVE, 0);
    write(kpti_data::USER_RAX, 0);
    write(kpti_data::FPU_PTR, 0);
    write(kpti_data::FPU_MASK, crate::kernel::fpu::mask() as u64);
    write(
        kpti_data::FPU_SCRATCH_PTR,
        cpu::data_va(index) + kpti_data::FPU_SCRATCH as u64,
    );
}

pub fn set_fpu_mask(mask: u32) {
    write(kpti_data::FPU_MASK, mask as u64);
}

pub fn set_user_root(cr3: u64) {
    write(kpti_data::USER_CR3, cr3);
    write(kpti_data::ACTIVE, (cr3 != 0) as u64);
}

pub fn set_syscall_stack_top(top: u64) {
    write(kpti_data::SYSCALL_STACK_TOP, top);
}

pub fn set_iret_stack_top(top: u64) {
    write(kpti_data::IRET_STACK_TOP, top);
}

pub fn active() -> bool {
    read(kpti_data::ACTIVE) != 0
}

pub fn user_cr3() -> u64 {
    read(kpti_data::USER_CR3)
}

pub fn kernel_cr3() -> u64 {
    read(kpti_data::KERNEL_CR3)
}

pub fn fpu_ptr() -> u64 {
    read(kpti_data::FPU_PTR)
}

pub fn set_fpu_ptr(ptr: u64) {
    write(kpti_data::FPU_PTR, ptr);
}

pub fn fpu_scratch_ptr() -> u64 {
    read(kpti_data::FPU_SCRATCH_PTR)
}

pub fn current_cr3() -> u64 {
    Cr3::read().0.start_address().as_u64()
}

pub fn write_cr3(cr3: u64) {
    unsafe {
        Cr3::write(
            PhysFrame::containing_address(PhysAddr::new(cr3)),
            Cr3Flags::empty(),
        );
    }
}

pub fn enter_from() -> bool {
    let user = read(kpti_data::USER_CR3);
    let from_user = user != 0 && current_cr3() == user;
    if from_user {
        write_cr3(read(kpti_data::KERNEL_CR3));
    }
    crate::kernel::fpu::save_scratch();
    from_user
}

pub fn leave_to(from_user: bool) {
    crate::kernel::fpu::restore_scratch();
    if from_user {
        write_cr3(read(kpti_data::USER_CR3));
    }
}
