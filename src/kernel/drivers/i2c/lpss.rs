use core::ptr::{read_volatile, write_volatile};

use crate::kernel::utils::timer;

use super::lpss_spec::{
    Caps, CAPS, CLOCK_GATE, CLOCK_GATE_ENABLE, COMPONENT_TYPE, PRIVATE_OFFSET, REMAP_ADDR,
    RESETS, RESETS_RELEASE,
};

const COMPONENT_DESIGNWARE: u32 = super::DESIGNWARE_COMPONENT;
const SETTLE_ROUNDS: u32 = 100;
const SETTLE_CYCLES: u64 = 50_000;

pub fn caps(base: u64) -> Caps {
    Caps::from_raw(read32(base + PRIVATE_OFFSET + CAPS))
}

pub fn bring_up(base: u64) -> u32 {
    let private = base + PRIVATE_OFFSET;
    let gate = read32(private + CLOCK_GATE);
    write32(private + CLOCK_GATE, gate | CLOCK_GATE_ENABLE);
    write32(private + RESETS, 0);
    write32(private + RESETS, RESETS_RELEASE);
    write32(private + REMAP_ADDR, base as u32);
    write32(private + REMAP_ADDR + 4, (base >> 32) as u32);
    wait_component(base)
}

fn wait_component(base: u64) -> u32 {
    for _ in 0..SETTLE_ROUNDS {
        let value = read32(base + COMPONENT_TYPE);
        if value == COMPONENT_DESIGNWARE {
            return value;
        }
        timer::delay_cycles(SETTLE_CYCLES);
    }
    read32(base + COMPONENT_TYPE)
}

fn read32(address: u64) -> u32 {
    unsafe { read_volatile(address as *const u32) }
}

fn write32(address: u64, value: u32) {
    unsafe {
        write_volatile(address as *mut u32, value);
    }
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
}
