mod state;

use core::arch::asm;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};

pub use state::FpuState;

use crate::kernel::memory::paging::kpti;

const MXCSR_DEFAULT: u32 = 0x1F80;
const XSAVE_AVX_MASK: u32 = 0x7;

static XSAVE_MASK: AtomicU32 = AtomicU32::new(0);

pub fn mask() -> u32 {
    XSAVE_MASK.load(Ordering::Acquire)
}

pub fn enable_xsave() -> bool {
    let leaf = core::arch::x86_64::__cpuid(0);
    let leaf1 = core::arch::x86_64::__cpuid(1);
    if leaf.eax < 0xD || leaf1.ecx & (1 << 26) == 0 || leaf1.ecx & (1 << 28) == 0 {
        return false;
    }
    let supported = core::arch::x86_64::__cpuid_count(0xD, 0);
    if supported.eax & XSAVE_AVX_MASK != XSAVE_AVX_MASK {
        return false;
    }
    use x86_64::registers::control::{Cr4, Cr4Flags};
    let mut cr4 = Cr4::read();
    cr4.insert(Cr4Flags::OSXSAVE);
    unsafe { Cr4::write(cr4) };
    unsafe { xsetbv(0, XSAVE_AVX_MASK as u64) };
    if unsafe { core::arch::x86_64::_xgetbv(0) } & XSAVE_AVX_MASK as u64 != XSAVE_AVX_MASK as u64 {
        return false;
    }
    XSAVE_MASK.store(XSAVE_AVX_MASK, Ordering::Release);
    true
}

pub fn initial() -> FpuState {
    let mut live = FpuState::zeroed();
    let mut fresh = FpuState::zeroed();
    unsafe {
        save_area(live.data.as_mut_ptr());
        asm!("fninit", options(nostack, preserves_flags));
        asm!(
            "ldmxcsr [{}]",
            in(reg) &MXCSR_DEFAULT,
            options(nostack, preserves_flags)
        );
        save_area(fresh.data.as_mut_ptr());
        load_area(live.data.as_ptr());
    }
    fresh
}

pub fn bind_current(state: &FpuState) {
    kpti::set_fpu_ptr(state as *const FpuState as u64);
}

pub fn save_scratch() {
    let ptr = kpti::fpu_scratch_ptr();
    if ptr != 0 {
        unsafe { save_area(ptr as *mut u8) };
    }
}

pub fn restore_scratch() {
    let ptr = kpti::fpu_scratch_ptr();
    if ptr != 0 {
        unsafe { load_area(ptr as *const u8) };
    }
}

pub fn commit_scratch() {
    let scratch = kpti::fpu_scratch_ptr();
    let target = kpti::fpu_ptr();
    if scratch != 0 && target != 0 {
        unsafe {
            ptr::copy_nonoverlapping(
                scratch as *const u8,
                target as *mut u8,
                core::mem::size_of::<FpuState>(),
            );
        }
    }
}

unsafe fn save_area(dst: *mut u8) {
    let mask = mask();
    if mask != 0 {
        asm!(
            "xsave64 [{}]",
            in(reg) dst,
            in("eax") mask,
            in("edx") 0u32,
            options(nostack, preserves_flags)
        );
    } else {
        asm!("fxsave64 [{}]", in(reg) dst, options(nostack, preserves_flags));
    }
}

unsafe fn load_area(src: *const u8) {
    let mask = mask();
    if mask != 0 {
        asm!(
            "xrstor64 [{}]",
            in(reg) src,
            in("eax") mask,
            in("edx") 0u32,
            options(nostack, preserves_flags)
        );
    } else {
        asm!("fxrstor64 [{}]", in(reg) src, options(nostack, preserves_flags));
    }
}

unsafe fn xsetbv(index: u32, value: u64) {
    asm!(
        "xsetbv",
        in("ecx") index,
        in("eax") value as u32,
        in("edx") (value >> 32) as u32,
        options(nostack)
    );
}
