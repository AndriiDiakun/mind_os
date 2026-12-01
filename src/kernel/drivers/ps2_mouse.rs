use crate::kernel::drivers::input::MouseBatch;
use crate::kernel::drivers::ps2;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::timer;
use core::sync::atomic::{AtomicBool, Ordering};
use x86_64::instructions::interrupts::without_interrupts;

const PACKET_BYTES: usize = 3;
const PACKET_ALWAYS_ONE: u8 = 0x08;
const PACKET_BUTTONS: u8 = 0x07;
const PACKET_X_OVERFLOW: u8 = 0x40;
const PACKET_Y_OVERFLOW: u8 = 0x80;

const DEVICE_IDENTIFY: u8 = 0xF2;
const DEVICE_RESET: u8 = 0xFF;
const DEVICE_SET_DEFAULTS: u8 = 0xF6;
const DEVICE_ENABLE: u8 = 0xF4;
const DEVICE_ACK: u8 = 0xFA;
const DEVICE_RESEND: u8 = 0xFE;
const DEVICE_SELF_TEST: u8 = 0xAA;
const PROBE_TIMEOUT_MS: u64 = 80;
const RESET_TIMEOUT_MS: u64 = 500;

static PRESENT: AtomicBool = AtomicBool::new(false);
static ENABLED: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);
static STATE: SpinMutex<MouseState> = SpinMutex::new(MouseState::new());

struct MouseState {
    packet: [u8; PACKET_BYTES],
    length: usize,
    buttons: u8,
    pending: MouseBatch,
}

impl MouseState {
    const fn new() -> Self {
        Self {
            packet: [0u8; PACKET_BYTES],
            length: 0,
            buttons: 0,
            pending: MouseBatch::new(),
        }
    }

    fn feed(&mut self, byte: u8) {
        if self.length == 0 && byte & PACKET_ALWAYS_ONE == 0 {
            return;
        }
        self.packet[self.length] = byte;
        self.length += 1;
        if self.length == PACKET_BYTES {
            self.length = 0;
            self.decode();
        }
    }

    fn decode(&mut self) {
        let flags = self.packet[0];
        self.buttons = flags & PACKET_BUTTONS;
        if !STARTED.swap(true, Ordering::Relaxed) {
            bootlog::log("MOUSE: PS/2 aux first report received\n");
        }
        if flags & (PACKET_X_OVERFLOW | PACKET_Y_OVERFLOW) != 0 {
            self.pending.reports += 1;
            self.pending.saturated += 1;
        } else {
            let dx = self.packet[1] as i8 as i32;
            let dy = -(self.packet[2] as i8 as i32);
            self.pending.push_motion(dx, dy, 0);
        }
        self.pending.buttons |= self.buttons;
    }

    fn take(&mut self) -> MouseBatch {
        let mut batch = core::mem::replace(&mut self.pending, MouseBatch::new());
        batch.buttons = self.buttons;
        batch
    }

    fn reset(&mut self) {
        self.packet = [0u8; PACKET_BYTES];
        self.length = 0;
        self.buttons = 0;
        self.pending = MouseBatch::new();
    }
}

pub fn probe() -> bool {
    if !ps2::write_command(ps2::CMD_ENABLE_AUX) {
        return false;
    }
    let deadline = timer::deadline_ms(PROBE_TIMEOUT_MS);
    if !ps2::write_aux(DEVICE_IDENTIFY) {
        return false;
    }
    let mut acknowledged = false;
    let mut resend = 0;
    loop {
        let Some(byte) = ps2::read_device_byte(deadline, true) else {
            break;
        };
        match byte {
            DEVICE_ACK => acknowledged = true,
            DEVICE_RESEND if resend == 0 => {
                resend += 1;
                if !ps2::write_aux(DEVICE_IDENTIFY) {
                    return false;
                }
            }
            DEVICE_RESEND => break,
            id if acknowledged => {
                bootlog::log(&alloc::format!("MOUSE: PS/2 aux identify {:#04x}\n", id));
                PRESENT.store(true, Ordering::Relaxed);
                return true;
            }
            _ => {}
        }
    }
    if acknowledged {
        bootlog::log("MOUSE: PS/2 aux identify incomplete\n");
        PRESENT.store(true, Ordering::Relaxed);
        return true;
    }
    bootlog::log("MOUSE: PS/2 aux not present\n");
    false
}

pub fn initialize() {
    if !PRESENT.load(Ordering::Relaxed) {
        return;
    }
    if !reset() {
        bootlog::log("MOUSE: PS/2 aux reset failed, using defaults\n");
        command(DEVICE_SET_DEFAULTS);
    }
    if command(DEVICE_ENABLE) {
        ENABLED.store(true, Ordering::Relaxed);
        bootlog::log("MOUSE: PS/2 aux reporting enabled\n");
    } else {
        bootlog::log("MOUSE: PS/2 aux enable failed\n");
    }
}

fn reset() -> bool {
    if !ps2::write_aux(DEVICE_RESET) {
        return false;
    }
    let deadline = timer::deadline_ms(RESET_TIMEOUT_MS);
    let mut acknowledged = false;
    loop {
        let Some(byte) = ps2::read_device_byte(deadline, true) else {
            return false;
        };
        match byte {
            DEVICE_ACK => acknowledged = true,
            DEVICE_SELF_TEST if acknowledged => return true,
            0x00 if acknowledged => return true,
            DEVICE_RESEND => return false,
            _ => {}
        }
    }
}

fn command(value: u8) -> bool {
    if !ps2::write_aux(value) {
        return false;
    }
    let deadline = timer::deadline_ms(PROBE_TIMEOUT_MS);
    loop {
        let Some(byte) = ps2::read_device_byte(deadline, true) else {
            return false;
        };
        match byte {
            DEVICE_ACK => return true,
            DEVICE_RESEND => return false,
            _ => {}
        }
    }
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn poll() -> MouseBatch {
    if !ENABLED.load(Ordering::Relaxed) {
        return MouseBatch::new();
    }
    without_interrupts(|| {
        ps2::drain();
        let mut state = STATE.lock();
        while let Some(byte) = ps2::take_mouse_byte() {
            state.feed(byte);
        }
        state.take()
    })
}

pub fn flush() {
    without_interrupts(|| {
        ps2::drain();
        ps2::flush_mouse();
        STATE.lock().reset();
    });
}
