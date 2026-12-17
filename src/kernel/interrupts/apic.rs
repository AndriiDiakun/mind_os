use super::dispatch;
use crate::kernel::cpu::MAX_CPUS;
use crate::kernel::memory::paging;
use crate::kernel::memory::paging::kpti;
use crate::kernel::utils::cmos;
use crate::kernel::utils::port::{inb, outb};
use crate::kernel::utils::bootlog;
use crate::kernel::utils::timer;
use alloc::format;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use x86_64::registers::model_specific::Msr;
use x86_64::structures::idt::InterruptStackFrame;

pub const TIMER_VECTOR: usize = 32;
pub const RESCHEDULE_VECTOR: usize = 0xF0;
pub const SPURIOUS_VECTOR: u8 = 0xFF;

const TICK_HZ: u64 = timer::TICK_HZ;
const PIT_HZ: u64 = 1_193_182;
const CALIBRATE_MS: u64 = 50;

const REG_TPR: usize = 0x080 / 4;
const REG_EOI: usize = 0x0B0 / 4;
const REG_ID: usize = 0x020 / 4;
const REG_ICR_LOW: usize = 0x300 / 4;
const REG_ICR_HIGH: usize = 0x310 / 4;
const ICR_SELF: u32 = 1 << 18;
const ICR_DELIVERY_STATUS: u32 = 1 << 12;
const REG_SPURIOUS: usize = 0x0F0 / 4;
const REG_LVT_TIMER: usize = 0x320 / 4;
const REG_LVT_LINT0: usize = 0x350 / 4;
const REG_LVT_LINT1: usize = 0x360 / 4;
const REG_LVT_ERROR: usize = 0x370 / 4;
const REG_TIMER_ICR: usize = 0x380 / 4;
const REG_TIMER_CCR: usize = 0x390 / 4;
const REG_TIMER_DCR: usize = 0x3E0 / 4;

const LVT_MASKED: u32 = 1 << 16;
const LVT_PERIODIC: u32 = 1 << 17;
const DIVIDE_BY_16: u32 = 0x3;

static BASE: AtomicUsize = AtomicUsize::new(0);
static X2APIC: AtomicBool = AtomicBool::new(false);
static FREQUENCY: AtomicU64 = AtomicU64::new(0);
static CPU_IDS: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(u32::MAX) }; MAX_CPUS];

const MSR_APIC_BASE: u32 = 0x1B;
const MSR_X2APIC_BASE: u32 = 0x800;
const APIC_BASE_ENABLE: u64 = 1 << 11;
const APIC_BASE_X2APIC: u64 = 1 << 10;

fn reg(offset: usize) -> *mut u32 {
    let base = BASE.load(Ordering::Relaxed);
    (base + offset * 4) as *mut u32
}

fn x2_msr(offset: usize) -> Msr {
    Msr::new(MSR_X2APIC_BASE + ((offset * 4) >> 4) as u32)
}

fn read_reg(offset: usize) -> u32 {
    if X2APIC.load(Ordering::Relaxed) {
        (unsafe { x2_msr(offset).read() }) as u32
    } else {
        unsafe { read_volatile(reg(offset)) }
    }
}

fn write_reg(offset: usize, value: u32) {
    if X2APIC.load(Ordering::Relaxed) {
        unsafe { x2_msr(offset).write(u64::from(value)) };
    } else {
        unsafe { write_volatile(reg(offset), value) };
    }
}

pub(crate) fn end_of_interrupt() {
    write_reg(REG_EOI, 0);
}

pub(crate) fn lapic_id_full() -> u32 {
    let raw = read_reg(REG_ID);
    if X2APIC.load(Ordering::Relaxed) {
        raw
    } else {
        raw >> 24
    }
}

pub(crate) fn lapic_id() -> u8 {
    (lapic_id_full() & 0xFF) as u8
}

pub(crate) fn register_cpu(index: usize) {
    if let Some(slot) = CPU_IDS.get(index) {
        slot.store(lapic_id_full(), Ordering::Release);
    }
}

pub(crate) fn cpu_id(index: usize) -> Option<u32> {
    let id = CPU_IDS.get(index)?.load(Ordering::Acquire);
    if id == u32::MAX {
        None
    } else {
        Some(id)
    }
}

pub(crate) fn send_reschedule(destination: u32) -> bool {
    send_ipi(destination, RESCHEDULE_VECTOR as u32)
}

pub(crate) fn send_ipi(destination: u32, low: u32) -> bool {
    let x2apic = X2APIC.load(Ordering::Relaxed);
    if !x2apic && destination > 0xFF {
        return false;
    }
    if !wait_delivery() {
        return false;
    }
    let high = if x2apic {
        destination
    } else {
        destination << 24
    };
    write_reg(REG_ICR_HIGH, high);
    write_reg(REG_ICR_LOW, low);
    true
}

fn wait_delivery() -> bool {
    for _ in 0..1_000_000 {
        if read_reg(REG_ICR_LOW) & ICR_DELIVERY_STATUS == 0 {
            return true;
        }
        core::hint::spin_loop();
    }
    false
}

#[allow(dead_code)]
pub(crate) fn send_self_ipi(vector: u8) {
    write_reg(REG_ICR_HIGH, 0);
    write_reg(REG_ICR_LOW, u32::from(vector) | ICR_SELF);
}

pub fn prepare() -> bool {
    let raw = unsafe { Msr::new(MSR_APIC_BASE).read() };
    let base = raw & 0xFFFF_F000;
    if base == 0 {
        bootlog::log("APIC: local APIC not available, timer disabled\n");
        return false;
    }
    if !paging::ensure_device_range(base, 4096) {
        bootlog::log("APIC: local APIC page cannot be mapped uncached, timer disabled\n");
        return false;
    }
    bootlog::log(&format!("APIC: local APIC page {:#x} mapped uncached\n", base));
    let mut updated = raw;
    if raw & APIC_BASE_ENABLE == 0 {
        updated = raw | APIC_BASE_ENABLE;
        bootlog::log("APIC: global APIC enable (MSR 0x1B bit 11) was off, turned on\n");
    }
    X2APIC.store(updated & APIC_BASE_X2APIC != 0, Ordering::Relaxed);
    if updated != raw {
        unsafe { Msr::new(MSR_APIC_BASE).write(updated) };
    }
    BASE.store(base as usize, Ordering::Relaxed);
    register_cpu(0);

    write_reg(REG_TPR, 0);
    write_reg(REG_LVT_TIMER, LVT_MASKED);
    write_reg(REG_LVT_LINT0, LVT_MASKED);
    write_reg(REG_LVT_LINT1, LVT_MASKED);
    write_reg(REG_LVT_ERROR, LVT_MASKED);
    write_reg(REG_SPURIOUS, 0x100 | SPURIOUS_VECTOR as u32);
    bootlog::log(&format!(
        "APIC: base={:#x} mode={} svr={:#x}\n",
        base,
        if X2APIC.load(Ordering::Relaxed) { "x2apic" } else { "xapic" },
        read_reg(REG_SPURIOUS)
    ));

    dispatch::register(SPURIOUS_VECTOR as usize, "apic-spurious", spurious_handler);
    dispatch::register(RESCHEDULE_VECTOR, "apic-reschedule", reschedule_handler);
    true
}

pub fn prepare_ap() -> bool {
    let raw = unsafe { Msr::new(MSR_APIC_BASE).read() };
    let base = raw & 0xFFFF_F000;
    if base == 0 {
        return false;
    }
    let mut updated = raw | APIC_BASE_ENABLE;
    if X2APIC.load(Ordering::Relaxed) {
        updated |= APIC_BASE_X2APIC;
    }
    if updated != raw {
        unsafe { Msr::new(MSR_APIC_BASE).write(updated) };
    }
    write_reg(REG_TPR, 0);
    write_reg(REG_LVT_TIMER, LVT_MASKED);
    write_reg(REG_LVT_LINT0, LVT_MASKED);
    write_reg(REG_LVT_LINT1, LVT_MASKED);
    write_reg(REG_LVT_ERROR, LVT_MASKED);
    write_reg(REG_SPURIOUS, 0x100 | SPURIOUS_VECTOR as u32);
    true
}

pub fn start() -> bool {
    let frequency = match calibrate() {
        Some(hz) => hz,
        None => {
            bootlog::log("APIC: timer calibration failed, timer disabled\n");
            return false;
        }
    };

    let initial = ((frequency / TICK_HZ) as u32).max(16);
    write_reg(REG_TIMER_DCR, DIVIDE_BY_16);
    write_reg(REG_TIMER_ICR, initial);
    write_reg(REG_LVT_TIMER, TIMER_VECTOR as u32 | LVT_PERIODIC);
    FREQUENCY.store(frequency, Ordering::Release);

    bootlog::log(&format!(
        "APIC: local APIC programmed, timer calibrated at {} kHz, tick at 100 Hz\n",
        frequency / 1000
    ));
    true
}

pub fn start_cpu() -> bool {
    let frequency = FREQUENCY.load(Ordering::Acquire);
    if frequency == 0 {
        return false;
    }
    let initial = ((frequency / TICK_HZ) as u32).max(16);
    write_reg(REG_TIMER_DCR, DIVIDE_BY_16);
    write_reg(REG_TIMER_ICR, initial);
    write_reg(REG_LVT_TIMER, TIMER_VECTOR as u32 | LVT_PERIODIC);
    true
}

pub fn verify() -> bool {
    let start_ticks = timer::ticks();
    let start_tsc = timer::read_tsc();
    let budget = timer::tsc_hz().map(|hz| hz / 5);
    let mut spins = 0u64;
    loop {
        if timer::ticks() != start_ticks {
            return true;
        }
        match budget {
            Some(limit) => {
                if timer::read_tsc().wrapping_sub(start_tsc) > limit {
                    return false;
                }
            }
            None => {
                spins = spins.saturating_add(1);
                if spins >= timer::FALLBACK_SPINS {
                    return false;
                }
            }
        }
        core::hint::spin_loop();
    }
}

pub fn write_task_priority(class: u8) {
    write_reg(REG_TPR, u32::from(class));
}

fn calibrate() -> Option<u64> {
    write_reg(REG_TIMER_DCR, DIVIDE_BY_16);
    write_reg(REG_LVT_TIMER, TIMER_VECTOR as u32);
    write_reg(REG_TIMER_ICR, u32::MAX);

    bootlog::log("APIC: calibrating timer via RTC UIP window\n");
    if !(cmos::wait_uip(false) && cmos::wait_uip(true)) {
        bootlog::log(&alloc::format!(
            "APIC: RTC UIP window unavailable (reg_a={:#04x}), falling back to PIT\n",
            cmos::read(0x0A)
        ));
        return pit_calibrate();
    }
    let started = read_reg(REG_TIMER_CCR);
    if !(cmos::wait_uip(false) && cmos::wait_uip(true)) {
        bootlog::log("APIC: UIP window lost mid-calibration, falling back to PIT\n");
        return pit_calibrate();
    }
    let finished = read_reg(REG_TIMER_CCR);

    let hz = u64::from(started.wrapping_sub(finished));
    if hz == 0 {
        bootlog::log("APIC: calibration window produced no ticks\n");
        return None;
    }
    Some(hz)
}

fn pit_calibrate() -> Option<u64> {
    let pit_ticks = (PIT_HZ * CALIBRATE_MS / 1000) as u16;
    unsafe {
        outb(0x61, (inb(0x61) & 0xFD) | 0x01);
        outb(0x43, 0xB0);
        outb(0x42, pit_ticks as u8);
        outb(0x42, (pit_ticks >> 8) as u8);

        let started = read_reg(REG_TIMER_CCR);
        pit_window_wait();
        let finished = read_reg(REG_TIMER_CCR);
        outb(0x61, inb(0x61) & 0xFE);

        let elapsed = u64::from(started.wrapping_sub(finished));
        let hz = elapsed * PIT_HZ / u64::from(pit_ticks);
        if hz == 0 {
            bootlog::log(&format!(
                "APIC: calibration window produced no ticks (ccr {:#x} -> {:#x})\n",
                started, finished
            ));
            return None;
        }
        Some(hz)
    }
}

fn pit_window_wait() {
    let mut guard: u32 = 0;
    while pit_count() != 0 {
        guard += 1;
        if guard > 40_000_000 {
            break;
        }
        core::hint::spin_loop();
    }
}

fn pit_count() -> u16 {
    unsafe {
        outb(0x43, 0xD4);
        let low = inb(0x42);
        let high = inb(0x42);
        u16::from_le_bytes([low, high])
    }
}

extern "x86-interrupt" fn spurious_handler(_frame: InterruptStackFrame) {
    let from_user = kpti::enter_from();
    if read_reg(REG_SPURIOUS) & (1 << 12) == 0 {
        end_of_interrupt();
    }
    kpti::leave_to(from_user);
}

extern "x86-interrupt" fn reschedule_handler(_frame: InterruptStackFrame) {
    let from_user = kpti::enter_from();
    end_of_interrupt();
    kpti::leave_to(from_user);
}
