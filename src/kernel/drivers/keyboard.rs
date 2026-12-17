use crate::kernel::drivers::keymap;
use crate::kernel::drivers::keys::{numpad_key, Key, Numpad};
use crate::kernel::drivers::{led_state, ps2, ps2_leds};
use crate::kernel::utils::bootlog;
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::timer;
use alloc::collections::VecDeque;
use core::sync::atomic::{AtomicBool, Ordering};
use x86_64::instructions::interrupts::without_interrupts;

const QUEUE_LIMIT: usize = 16;
const PROBE_TIMEOUT_MS: u64 = 80;
const DEVICE_IDENTIFY: u8 = 0xF2;
const DEVICE_ACK: u8 = 0xFA;
const DEVICE_RESEND: u8 = 0xFE;

static ATTACHED: AtomicBool = AtomicBool::new(false);
static STATE: SpinMutex<KbdState> = SpinMutex::new(KbdState {
    decoder: Ps2Decoder::new(),
    queue: VecDeque::new(),
});

struct KbdState {
    decoder: Ps2Decoder,
    queue: VecDeque<Key>,
}

struct Ps2Decoder {
    shift: bool,
    extended: bool,
    ctrl: bool,
    alt: bool,
}

fn numpad_scancode(code: u8) -> Option<Numpad> {
    Some(match code {
        0x47 => Numpad::Num7,
        0x48 => Numpad::Num8,
        0x49 => Numpad::Num9,
        0x4B => Numpad::Num4,
        0x4C => Numpad::Num5,
        0x4D => Numpad::Num6,
        0x4F => Numpad::Num1,
        0x50 => Numpad::Num2,
        0x51 => Numpad::Num3,
        0x52 => Numpad::Num0,
        0x53 => Numpad::Dot,
        0x37 => Numpad::Star,
        0x4A => Numpad::Minus,
        0x4E => Numpad::Plus,
        _ => return None,
    })
}

impl Ps2Decoder {
    const fn new() -> Self {
        Self {
            shift: false,
            extended: false,
            ctrl: false,
            alt: false,
        }
    }

    fn decode(&mut self, scancode: u8) -> Option<Key> {
        if scancode == 0xE0 {
            self.extended = true;
            return None;
        }

        if self.extended {
            self.extended = false;
            return match scancode {
                0x1D => {
                    self.ctrl = true;
                    None
                }
                0x9D => {
                    self.ctrl = false;
                    None
                }
                0x38 => {
                    self.press_alt();
                    None
                }
                0xB8 => {
                    self.alt = false;
                    None
                }
                0x48 => Some(if self.ctrl {
                    Key::PageUp
                } else {
                    Key::Up
                }),
                0x50 => Some(if self.ctrl {
                    Key::PageDown
                } else {
                    Key::Down
                }),
                0x4B => Some(Key::Left),
                0x4D => Some(Key::Right),
                0x47 => Some(Key::Home),
                0x4F => Some(Key::End),
                0x49 => Some(Key::PageUp),
                0x51 => Some(Key::PageDown),
                0x53 => Some(Key::Delete),
                0x1C => numpad_key(Numpad::Enter, led_state::num()),
                0x35 => numpad_key(Numpad::Slash, led_state::num()),
                _ => None,
            };
        }

        match scancode {
            0x2A | 0x36 => self.press_shift().then_some(Key::Layout),
            0xAA | 0xB6 => {
                self.shift = false;
                None
            }
            0x38 => self.press_alt().then_some(Key::Layout),
            0xB8 => {
                self.alt = false;
                None
            }
            0x01 => Some(Key::Escape),
            0x0F if !self.alt => Some(Key::Tab),
            0x3A => {
                led_state::toggle_caps();
                None
            }
            0x45 => {
                led_state::toggle_num();
                None
            }
            0x46 => {
                led_state::toggle_scroll();
                None
            }
            0x1D => {
                self.ctrl = true;
                None
            }
            0x9D => {
                self.ctrl = false;
                None
            }
            0x0E if !self.ctrl => Some(Key::Backspace),
            0x1C if !self.ctrl => Some(Key::Enter),
            0x57 => Some(Key::F11),
            code if code < 0x80 => {
                if self.ctrl {
                    match code {
                        0x2E => Some(Key::Copy),
                        0x2F => Some(Key::Paste),
                        0x1F => Some(Key::Save),
                        _ => None,
                    }
                } else if let Some(pad) = numpad_scancode(code) {
                    numpad_key(pad, led_state::num())
                } else {
                    self.map_scancode(code).map(Key::Char)
                }
            }
            _ => None,
        }
    }

    fn press_shift(&mut self) -> bool {
        if self.shift {
            return false;
        }
        self.shift = true;
        if self.alt {
            keymap::cycle_layout();
            return true;
        }
        false
    }

    fn press_alt(&mut self) -> bool {
        if self.alt {
            return false;
        }
        self.alt = true;
        if self.shift {
            keymap::cycle_layout();
            return true;
        }
        false
    }

    fn map_scancode(&self, code: u8) -> Option<char> {
        let physical = keymap::ps2_physical(code)?;
        Some(keymap::char_for(
            keymap::layout(),
            physical,
            self.shift,
            led_state::caps(),
        ))
    }
}

pub fn probe() -> bool {
    let found = probe_device();
    ATTACHED.store(found, Ordering::Relaxed);
    if found {
        ps2_leds::sync();
    }
    found
}

fn probe_device() -> bool {
    if !ps2::write_command(ps2::CMD_ENABLE_KEYBOARD) {
        return false;
    }
    let deadline = timer::deadline_ms(PROBE_TIMEOUT_MS);
    let mut resend = 0;
    if !ps2::write_data(DEVICE_IDENTIFY) {
        return false;
    }
    loop {
        let Some(byte) = ps2::read_device_byte(deadline, false) else {
            return false;
        };
        match byte {
            DEVICE_ACK => {
                let mut id = [0u8; 2];
                let mut got = 0usize;
                while got < id.len() {
                    let Some(value) = ps2::read_device_byte(deadline, false) else {
                        break;
                    };
                    id[got] = value;
                    got += 1;
                }
                if got == id.len() && id[0] == 0xAB {
                    bootlog::log(&alloc::format!(
                        "KEYBOARD: PS/2 identify {:#04x} {:#04x}\n",
                        id[0], id[1]
                    ));
                    return true;
                }
                bootlog::log(&alloc::format!(
                    "KEYBOARD: PS/2 identify incomplete, {} byte(s)\n",
                    got
                ));
                return false;
            }
            DEVICE_RESEND if resend == 0 => {
                resend += 1;
                if !ps2::write_data(DEVICE_IDENTIFY) {
                    return false;
                }
            }
            DEVICE_RESEND | 0x00 => return false,
            _ => {}
        }
    }
}

pub fn present() -> bool {
    ATTACHED.load(Ordering::Relaxed)
}

pub fn shift_held() -> bool {
    without_interrupts(|| {
        let mut state = STATE.lock();
        state.drain_bytes();
        state.decoder.shift
    })
}

pub fn poll() -> Option<Key> {
    without_interrupts(|| {
        let key = {
            let mut state = STATE.lock();
            state.drain_bytes();
            state.queue.pop_front()
        };
        if ATTACHED.load(Ordering::Relaxed) {
            ps2_leds::sync();
        }
        key
    })
}

pub fn flush() {
    without_interrupts(|| {
        ps2::drain();
        ps2::flush_keyboard();
        let mut state = STATE.lock();
        state.decoder.extended = false;
        state.decoder.ctrl = false;
        state.decoder.alt = false;
        state.queue.clear();
    });
}

impl KbdState {
    fn drain_bytes(&mut self) {
        ps2::drain();
        while let Some(scancode) = ps2::take_keyboard_byte() {
            if let Some(key) = self.decoder.decode(scancode) {
                if self.queue.len() < QUEUE_LIMIT {
                    self.queue.push_back(key);
                }
            }
        }
    }
}
