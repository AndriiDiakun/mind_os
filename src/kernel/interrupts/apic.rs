use super::dispatch;
use crate::kernel::utils::cmos;
use crate::kernel::utils::port::{inb, outb};
use crate::kernel::utils::bootlog;
use crate::kernel::utils::timer;
use alloc::format;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use x86_64::registers::model_specific::Msr;
use x86_64::structures::idt::InterruptStackFrame;

pub const TIMER_VECTOR: usize = 32;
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

pub(crate) fn send_eoi() {
    write_reg(REG_EOI, 0);
}

pub(crate) fn lapic_id() -> u8 {
    (read_reg(REG_ID) >> 24) as u8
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

    dispatch::register(TIMER_VECTOR, "apic-timer", timer_handler);
    dispatch::register(SPURIOUS_VECTOR as usize, "apic-spurious", spurious_handler);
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

    timer::set_ticking(true);
    bootlog::log(&format!(
        "APIC: local APIC enabled, timer calibrated at {} kHz, tick at 100 Hz\n",
        frequency / 1000
    ));
    true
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

extern "x86-interrupt" fn timer_handler(_frame: InterruptStackFrame) {
    let _guard = dispatch::enter(dispatch::CLASS_TIMER);
    timer::tick();
    send_eoi();
}

extern "x86-interrupt" fn spurious_handler(_frame: InterruptStackFrame) {
    if read_reg(REG_SPURIOUS) & (1 << 12) == 0 {
        send_eoi();
    }
}
