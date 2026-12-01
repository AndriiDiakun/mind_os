use core::hint::spin_loop;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const TICK_HZ: u64 = 100;
pub const FALLBACK_SPINS: u64 = 50_000_000;

static TICKS: AtomicU64 = AtomicU64::new(0);
static TICKING: AtomicBool = AtomicBool::new(false);
static TSC_HZ: AtomicU64 = AtomicU64::new(0);

const TSC_SAMPLES: u32 = 3;
const TSC_SAMPLE_TICKS: u64 = 2;

#[inline(always)]
pub fn read_tsc() -> u64 {
    unsafe { core::arch::x86_64::_rdtsc() }
}

pub fn delay_cycles(cycles: u64) {
    let start = read_tsc();
    while read_tsc() - start < cycles {
        spin_loop();
    }
}

pub fn set_ticking(active: bool) {
    TICKING.store(active, Ordering::Relaxed);
}

pub fn is_ticking() -> bool {
    TICKING.load(Ordering::Relaxed)
}

pub fn tick() {
    TICKS.fetch_add(1, Ordering::Relaxed);
}

pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

pub fn uptime_ms() -> u64 {
    ticks() * 1000 / TICK_HZ
}

pub fn deadline_ms(ms: u64) -> u64 {
    ticks() + ms * TICK_HZ / 1000
}

pub fn timeout_elapsed(deadline: u64) -> bool {
    ticks() >= deadline
}

pub fn remaining_ms(deadline: u64) -> u64 {
    let now = ticks();
    if now >= deadline {
        0
    } else {
        (deadline - now) * 1000 / TICK_HZ
    }
}

pub fn tsc_hz() -> Option<u64> {
    let cached = TSC_HZ.load(Ordering::Relaxed);
    if cached != 0 {
        return Some(cached);
    }
    if !is_ticking() {
        return None;
    }
    let mut best = u64::MAX;
    for _ in 0..TSC_SAMPLES {
        let start_ticks = ticks();
        let start = read_tsc();
        let mut spins = 0u64;
        while ticks().wrapping_sub(start_ticks) < TSC_SAMPLE_TICKS {
            spins = spins.saturating_add(1);
            if spins >= FALLBACK_SPINS {
                return None;
            }
            spin_loop();
        }
        let delta = read_tsc().wrapping_sub(start);
        if delta != 0 && delta < best {
            best = delta;
        }
    }
    if best == u64::MAX {
        return None;
    }
    let hz = best.saturating_mul(TICK_HZ) / TSC_SAMPLE_TICKS;
    if hz == 0 {
        return None;
    }
    TSC_HZ.store(hz, Ordering::Relaxed);
    Some(hz)
}
