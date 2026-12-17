use core::sync::atomic::{AtomicU64, Ordering};

use super::entry;
use crate::kernel::cpu::{self, MAX_CPUS};
use crate::kernel::interrupts::{exceptions, gdt};

pub const KIND_DIVIDE_ERROR: u64 = 1;
pub const KIND_OVERFLOW: u64 = 2;
pub const KIND_BOUND_RANGE: u64 = 3;
pub const KIND_INVALID_OPCODE: u64 = 4;
pub const KIND_DEVICE_NOT_AVAILABLE: u64 = 5;
pub const KIND_X87_FPE: u64 = 6;
pub const KIND_SIMD_FPE: u64 = 7;
pub const KIND_VIRTUALIZATION: u64 = 8;
pub const KIND_HV_INJECTION: u64 = 9;
pub const KIND_INVALID_TSS: u64 = 10;
pub const KIND_SEGMENT_NOT_PRESENT: u64 = 11;
pub const KIND_STACK_SEGMENT_FAULT: u64 = 12;
pub const KIND_GENERAL_PROTECTION: u64 = 13;
pub const KIND_ALIGNMENT_CHECK: u64 = 14;
pub const KIND_CP_PROTECTION: u64 = 15;
pub const KIND_VMM_COMMUNICATION: u64 = 16;
pub const KIND_SECURITY_EXCEPTION: u64 = 17;
pub const KIND_PAGE_FAULT: u64 = 18;

#[derive(Clone, Copy)]
pub struct Fault {
    pub kind: u64,
    pub error: u64,
    pub rip: u64,
    pub address: u64,
}

static KIND: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static ERROR: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static RIP: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static ADDRESS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

pub fn reset() {
    let index = cpu::current();
    KIND[index].store(0, Ordering::Release);
    ERROR[index].store(0, Ordering::Release);
    RIP[index].store(0, Ordering::Release);
    ADDRESS[index].store(0, Ordering::Release);
}

pub fn last() -> Option<Fault> {
    let index = cpu::current();
    let kind = KIND[index].load(Ordering::Acquire);
    if kind == 0 {
        return None;
    }
    Some(Fault {
        kind,
        error: ERROR[index].load(Ordering::Acquire),
        rip: RIP[index].load(Ordering::Acquire),
        address: ADDRESS[index].load(Ordering::Acquire),
    })
}

pub const fn name(kind: u64) -> &'static str {
    match kind {
        KIND_DIVIDE_ERROR => exceptions::EXC_DIVIDE_ERROR,
        KIND_OVERFLOW => exceptions::EXC_OVERFLOW,
        KIND_BOUND_RANGE => exceptions::EXC_BOUND_RANGE,
        KIND_INVALID_OPCODE => exceptions::EXC_INVALID_OPCODE,
        KIND_DEVICE_NOT_AVAILABLE => exceptions::EXC_DEVICE_NOT_AVAILABLE,
        KIND_X87_FPE => exceptions::EXC_X87_FPE,
        KIND_SIMD_FPE => exceptions::EXC_SIMD_FPE,
        KIND_VIRTUALIZATION => exceptions::EXC_VIRTUALIZATION,
        KIND_HV_INJECTION => exceptions::EXC_HV_INJECTION,
        KIND_INVALID_TSS => exceptions::EXC_INVALID_TSS,
        KIND_SEGMENT_NOT_PRESENT => exceptions::EXC_SEGMENT_NOT_PRESENT,
        KIND_STACK_SEGMENT_FAULT => exceptions::EXC_STACK_SEGMENT_FAULT,
        KIND_GENERAL_PROTECTION => exceptions::EXC_GPF,
        KIND_ALIGNMENT_CHECK => exceptions::EXC_ALIGNMENT_CHECK,
        KIND_CP_PROTECTION => exceptions::EXC_CP_PROTECTION,
        KIND_VMM_COMMUNICATION => exceptions::EXC_VMM_COMMUNICATION,
        KIND_SECURITY_EXCEPTION => exceptions::EXC_SECURITY_EXCEPTION,
        KIND_PAGE_FAULT => exceptions::EXC_PAGE_FAULT,
        _ => "unknown fault",
    }
}

pub fn terminate(kind: u64, error: u64, rip: u64, address: u64) -> ! {
    let index = cpu::current();
    KIND[index].store(kind, Ordering::Release);
    ERROR[index].store(error, Ordering::Release);
    RIP[index].store(rip, Ordering::Release);
    ADDRESS[index].store(address, Ordering::Release);
    let kernel_data = gdt::selectors().map_or(0, |selectors| selectors.kernel_data.0 as u64);
    unsafe { entry::return_to_kernel(kernel_data) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_have_stable_names() {
        assert_eq!(name(KIND_PAGE_FAULT), "#PF Page Fault");
        assert_eq!(name(KIND_INVALID_OPCODE), "#UD Invalid Opcode");
        assert_eq!(name(999), "unknown fault");
    }

    #[test]
    fn last_returns_none_after_reset() {
        reset();
        assert!(last().is_none());
    }
}
