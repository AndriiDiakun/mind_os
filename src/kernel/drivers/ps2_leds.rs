use crate::kernel::drivers::led_state;
use crate::kernel::drivers::ps2;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::timer;
use alloc::format;

const CMD_SET_LEDS: u8 = 0xED;
const DEVICE_ACK: u8 = 0xFA;
const DEVICE_RESEND: u8 = 0xFE;
const ACK_TIMEOUT_CYCLES: u64 = 1 << 26;
const COMMAND_ATTEMPTS: u8 = 2;
const MAX_FAILURES: u8 = 3;

struct LedSync {
    sent: Option<u8>,
    target: Option<u8>,
    failures: u8,
}

static STATE: SpinMutex<LedSync> = SpinMutex::new(LedSync {
    sent: None,
    target: None,
    failures: 0,
});

pub fn sync() {
    let want = led_state::ps2_byte();
    let mut state = STATE.lock();
    if state.sent == Some(want) {
        return;
    }
    if state.target != Some(want) {
        state.target = Some(want);
        state.failures = 0;
    }
    if state.failures >= MAX_FAILURES {
        return;
    }
    if send(want) {
        state.sent = Some(want);
        state.failures = 0;
        bootlog::log(&format!("KEYBOARD: PS/2 LEDs {:#04x}\n", want));
    } else {
        state.failures += 1;
        if state.failures == MAX_FAILURES {
            bootlog::log(&format!("KEYBOARD: PS/2 LEDs {:#04x} not accepted\n", want));
        }
    }
}

fn send(value: u8) -> bool {
    for _ in 0..COMMAND_ATTEMPTS {
        if write_acknowledged(CMD_SET_LEDS) && write_acknowledged(value) {
            return true;
        }
    }
    false
}

fn write_acknowledged(value: u8) -> bool {
    ps2::write_data(value) && wait_acknowledged()
}

fn wait_acknowledged() -> bool {
    let start = timer::read_tsc();
    loop {
        if timer::read_tsc().wrapping_sub(start) >= ACK_TIMEOUT_CYCLES {
            return false;
        }
        let Some((byte, aux)) = ps2::poll_byte() else {
            core::hint::spin_loop();
            continue;
        };
        if aux {
            ps2::restore_mouse_byte(byte);
            continue;
        }
        match byte {
            DEVICE_ACK => return true,
            DEVICE_RESEND => return false,
            other => ps2::restore_keyboard_byte(other),
        }
    }
}
