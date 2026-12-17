use x86_64::registers::model_specific::Msr;

use crate::kernel::memory::paging::layout::{kpti_data, PAGE_SIZE, KPTI_DATA_VA};

pub const MAX_CPUS: usize = 32;

const IA32_GS_BASE: u32 = 0xC000_0101;

pub fn current() -> usize {
    let index: u64;
    unsafe {
        core::arch::asm!(
            "mov {}, gs:[{}]",
            out(reg) index,
            in(reg) kpti_data::CPU,
            options(nostack, preserves_flags)
        );
    }
    if index < MAX_CPUS as u64 {
        index as usize
    } else {
        0
    }
}

pub fn data_va(index: usize) -> u64 {
    KPTI_DATA_VA + index as u64 * PAGE_SIZE
}

pub fn bind_gs(index: usize) {
    unsafe {
        Msr::new(IA32_GS_BASE).write(data_va(index));
    }
}
