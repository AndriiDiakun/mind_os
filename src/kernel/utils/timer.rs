use super::port::{inb, outb};
use core::hint::spin_loop;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const TICK_HZ: u64 = 100;
pub const FALLBACK_SPINS: u64 = 50_000_000;

const PIT_HZ: u64 = 1_193_182;
const PIT_CALIBRATION_MS: u64 = 50;
const PIT_CHANNEL2: u16 = 0x42;
const PIT_COMMAND: u16 = 0x43;
const PIT_MODE0: u8 = 0xB0;
const PORT_61: u16 = 0x61;
const PIT_GATE: u8 = 0x01;
const PIT_SPEAKER: u8 = 0x02;
const PIT_OUT: u8 = 0x20;
const CALIBRATION_GUARD_CYCLES: u64 = 2_000_000_000;
const TICK_WINDOW_DIVISOR: u64 = 20;

static TICKS: AtomicU64 = AtomicU64::new(0);
static TICKING: AtomicBool = AtomicBool::new(false);
static TSC_HZ: AtomicU64 = AtomicU64::new(0);
static BOOT_TSC: AtomicU64 = AtomicU64::new(0);
static LAST_TICK_TSC: AtomicU64 = AtomicU64::new(0);

#[inline(always)]
pub fn read_tsc() -> u64 {
    unsafe { core::arch::x86_64::_rdtsc() }
}

pub fn init() {
    BOOT_TSC.store(read_tsc(), Ordering::Relaxed);
    if let Some(hz) = calibrate_tsc() {
        TSC_HZ.store(hz, Ordering::Relaxed);
    }
}

pub fn delay_cycles(cycles: u64) {
    let start = read_tsc();
    while read_tsc().wrapping_sub(start) < cycles {
        spin_loop();
    }
}

pub fn delay_ms(ms: u64) {
    let Some(hz) = tsc_hz() else {
        return;
    };
    delay_cycles((u128::from(hz) * u128::from(ms) / 1000) as u64);
}

pub fn set_ticking(active: bool) {
    TICKING.store(active, Ordering::Relaxed);
}

pub fn is_ticking() -> bool {
    TICKING.load(Ordering::Relaxed)
}

pub fn ticks_recent() -> bool {
    if !is_ticking() {
        return false;
    }
    let hz = TSC_HZ.load(Ordering::Relaxed);
    let last = LAST_TICK_TSC.load(Ordering::Relaxed);
    if hz == 0 || last == 0 {
        return false;
    }
    read_tsc().wrapping_sub(last) <= hz / TICK_WINDOW_DIVISOR
}

pub fn tick() {
    LAST_TICK_TSC.store(read_tsc(), Ordering::Relaxed);
    TICKS.fetch_add(1, Ordering::Relaxed);
}

pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

pub fn uptime_ms() -> u64 {
    elapsed_us() / 1000
}

pub fn deadline_ms(ms: u64) -> u64 {
    uptime_ms().saturating_add(ms)
}

pub fn timeout_elapsed(deadline: u64) -> bool {
    uptime_ms() >= deadline
}

pub fn remaining_ms(deadline: u64) -> u64 {
    let now = uptime_ms();
    if now >= deadline {
        0
    } else {
        deadline - now
    }
}

pub fn tsc_hz() -> Option<u64> {
    let hz = TSC_HZ.load(Ordering::Relaxed);
    (hz != 0).then_some(hz)
}

pub fn has_time_source() -> bool {
    TSC_HZ.load(Ordering::Relaxed) != 0 || is_ticking()
}

fn elapsed_us() -> u64 {
    let hz = TSC_HZ.load(Ordering::Relaxed);
    if hz != 0 {
        let delta = read_tsc().wrapping_sub(BOOT_TSC.load(Ordering::Relaxed));
        (u128::from(delta) * 1_000_000 / u128::from(hz)) as u64
    } else {
        ticks() * 1_000_000 / TICK_HZ
    }
}

fn calibrate_tsc() -> Option<u64> {
    let count = (PIT_HZ * PIT_CALIBRATION_MS / 1000) as u16;
    if count == 0 {
        return None;
    }
    unsafe {
        let saved = inb(PORT_61);
        outb(PORT_61, (saved & !PIT_SPEAKER) | PIT_GATE);
        outb(PIT_COMMAND, PIT_MODE0);
        outb(PIT_CHANNEL2, count as u8);
        outb(PIT_CHANNEL2, (count >> 8) as u8);
        let measured = measure_window(count);
        outb(PORT_61, saved);
        measured
    }
}

fn measure_window(count: u16) -> Option<u64> {
    let idle = read_tsc();
    while unsafe { inb(PORT_61) } & PIT_OUT != 0 {
        if read_tsc().wrapping_sub(idle) > CALIBRATION_GUARD_CYCLES / 20 {
            return None;
        }
        spin_loop();
    }
    let start = read_tsc();
    while unsafe { inb(PORT_61) } & PIT_OUT == 0 {
        if read_tsc().wrapping_sub(start) > CALIBRATION_GUARD_CYCLES {
            return None;
        }
        spin_loop();
    }
    let cycles = read_tsc().wrapping_sub(start);
    let hz = (u128::from(cycles) * u128::from(PIT_HZ) / u128::from(count)) as u64;
    (hz != 0).then_some(hz)
}
