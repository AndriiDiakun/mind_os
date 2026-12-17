use crate::kernel::drivers::{keyboard, ps2_mouse};
use crate::kernel::interrupts::{apic, dispatch, idt, ioapic};
use crate::kernel::memory::paging::kpti;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::port::{inb, outb};
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::timer;
use alloc::collections::VecDeque;
use x86_64::instructions::interrupts::without_interrupts;
use x86_64::structures::idt::InterruptStackFrame;

pub const KEYBOARD_IRQ: u8 = 1;
pub const MOUSE_IRQ: u8 = 12;
pub const CMD_ENABLE_KEYBOARD: u8 = 0xAE;
pub const CMD_ENABLE_AUX: u8 = 0xA8;

const CTRL_STATUS: u16 = 0x64;
const CTRL_DATA: u16 = 0x60;
const KEYBOARD_VECTOR: usize = 0x41;
const MOUSE_VECTOR: usize = 0x44;
const QUEUE_LIMIT: usize = 128;
const DRAIN_LIMIT: usize = 32;
const READ_TIMEOUT_MS: u64 = 80;
const WRITE_SPINS: usize = 20_000;

const STATUS_OUTPUT_FULL: u8 = 0x01;
const STATUS_AUX: u8 = 0x20;
const CMD_READ_CONFIG: u8 = 0x20;
const CMD_WRITE_CONFIG: u8 = 0x60;
const CMD_WRITE_AUX: u8 = 0xD4;
const CONFIG_IRQ1: u8 = 0x01;
const CONFIG_IRQ12: u8 = 0x02;
const CONFIG_KBD_CLOCK_OFF: u8 = 0x10;
const CONFIG_AUX_CLOCK_OFF: u8 = 0x20;
const CONFIG_TRANSLATE: u8 = 0x40;

struct Router {
    keyboard: VecDeque<u8>,
    mouse: VecDeque<u8>,
}

static ROUTER: SpinMutex<Router> = SpinMutex::new(Router {
    keyboard: VecDeque::new(),
    mouse: VecDeque::new(),
});

pub fn init_irq() {
    if unsafe { inb(CTRL_STATUS) } == 0xFF {
        return;
    }
    drain();
    keyboard::probe();
    let mouse = ps2_mouse::probe();
    if mouse {
        ps2_mouse::initialize();
    }
    if !ioapic::init() {
        bootlog::log("KEYBOARD: IOAPIC unavailable, polling mode\n");
        configure(false, false);
        return;
    }
    let keyboard_irq = if dispatch::register(KEYBOARD_VECTOR, "ps2-keyboard", irq_handler) {
        idt::install(KEYBOARD_VECTOR);
        true
    } else {
        bootlog::log("KEYBOARD: vector busy, polling mode\n");
        false
    };
    let mouse_irq = if mouse && dispatch::register(MOUSE_VECTOR, "ps2-mouse", irq_handler) {
        idt::install(MOUSE_VECTOR);
        true
    } else {
        false
    };
    configure(keyboard_irq, mouse_irq);
    if keyboard_irq {
        ioapic::redirect(KEYBOARD_IRQ, KEYBOARD_VECTOR as u8);
        bootlog::log("KEYBOARD: IRQ1 -> vector 0x41, interrupt mode\n");
    }
    if mouse_irq {
        ioapic::redirect(MOUSE_IRQ, MOUSE_VECTOR as u8);
        bootlog::log("MOUSE: IRQ12 -> vector 0x44, interrupt mode\n");
    }
}

pub fn write_command(command: u8) -> bool {
    for _ in 0..WRITE_SPINS {
        if unsafe { inb(CTRL_STATUS) } & 2 == 0 {
            unsafe { outb(CTRL_STATUS, command) };
            return true;
        }
    }
    false
}

pub fn write_data(value: u8) -> bool {
    for _ in 0..WRITE_SPINS {
        if unsafe { inb(CTRL_STATUS) } & 2 == 0 {
            unsafe { outb(CTRL_DATA, value) };
            return true;
        }
    }
    false
}

pub fn write_aux(value: u8) -> bool {
    write_command(CMD_WRITE_AUX) && write_data(value)
}

pub fn read_byte(deadline: u64) -> Option<u8> {
    loop {
        if timer::timeout_elapsed(deadline) {
            return None;
        }
        let status = unsafe { inb(CTRL_STATUS) };
        if status == 0xFF {
            return None;
        }
        if status & STATUS_OUTPUT_FULL != 0 {
            return Some(unsafe { inb(CTRL_DATA) });
        }
    }
}

pub fn read_device_byte(deadline: u64, mouse: bool) -> Option<u8> {
    loop {
        if timer::timeout_elapsed(deadline) {
            return None;
        }
        let status = unsafe { inb(CTRL_STATUS) };
        if status == 0xFF {
            return None;
        }
        if status & STATUS_OUTPUT_FULL == 0 {
            continue;
        }
        let byte = unsafe { inb(CTRL_DATA) };
        if (status & STATUS_AUX != 0) == mouse {
            return Some(byte);
        }
    }
}

pub fn drain() {
    without_interrupts(|| {
        let mut router = ROUTER.lock();
        for _ in 0..DRAIN_LIMIT {
            let status = unsafe { inb(CTRL_STATUS) };
            if status == 0xFF || status & STATUS_OUTPUT_FULL == 0 {
                break;
            }
            let byte = unsafe { inb(CTRL_DATA) };
            let queue = if status & STATUS_AUX != 0 {
                &mut router.mouse
            } else {
                &mut router.keyboard
            };
            push_bounded(queue, byte);
        }
    });
}

pub fn take_keyboard_byte() -> Option<u8> {
    without_interrupts(|| ROUTER.lock().keyboard.pop_front())
}

pub fn poll_byte() -> Option<(u8, bool)> {
    let status = unsafe { inb(CTRL_STATUS) };
    if status == 0xFF || status & STATUS_OUTPUT_FULL == 0 {
        return None;
    }
    let byte = unsafe { inb(CTRL_DATA) };
    Some((byte, status & STATUS_AUX != 0))
}

pub fn restore_keyboard_byte(byte: u8) {
    without_interrupts(|| push_bounded(&mut ROUTER.lock().keyboard, byte));
}

pub fn restore_mouse_byte(byte: u8) {
    without_interrupts(|| push_bounded(&mut ROUTER.lock().mouse, byte));
}

fn push_bounded(queue: &mut VecDeque<u8>, byte: u8) {
    if queue.len() >= QUEUE_LIMIT {
        queue.pop_front();
    }
    queue.push_back(byte);
}

pub fn take_mouse_byte() -> Option<u8> {
    without_interrupts(|| ROUTER.lock().mouse.pop_front())
}

pub fn flush_keyboard() {
    without_interrupts(|| ROUTER.lock().keyboard.clear());
}

pub fn flush_mouse() {
    without_interrupts(|| ROUTER.lock().mouse.clear());
}

fn configure(keyboard_irq: bool, mouse_irq: bool) {
    drain();
    let deadline = timer::deadline_ms(READ_TIMEOUT_MS);
    if !write_command(CMD_READ_CONFIG) {
        return;
    }
    let Some(config) = read_byte(deadline) else {
        return;
    };
    let mut config = (config | CONFIG_TRANSLATE) & !(CONFIG_KBD_CLOCK_OFF | CONFIG_AUX_CLOCK_OFF);
    config = if keyboard_irq {
        config | CONFIG_IRQ1
    } else {
        config & !CONFIG_IRQ1
    };
    config = if mouse_irq {
        config | CONFIG_IRQ12
    } else {
        config & !CONFIG_IRQ12
    };
    if write_command(CMD_WRITE_CONFIG) {
        write_data(config);
    }
}

extern "x86-interrupt" fn irq_handler(_frame: InterruptStackFrame) {
    let from_user = kpti::enter_from();
    drain();
    apic::end_of_interrupt();
    kpti::leave_to(from_user);
}
