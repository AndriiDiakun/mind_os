use crate::kernel::utils::port::{inb, outb};
use core::sync::atomic::{AtomicBool, Ordering};

const COM1: u16 = 0x3F8;
const IER: u16 = COM1 + 1;
const FCR: u16 = COM1 + 2;
const LCR: u16 = COM1 + 3;
const MCR: u16 = COM1 + 4;
const LSR: u16 = COM1 + 5;
const SCR: u16 = COM1 + 7;
const THR_EMPTY: u8 = 0x20;
const MAX_SPINS: u32 = 100_000;

static PRESENT: AtomicBool = AtomicBool::new(false);
static INITIALIZED: AtomicBool = AtomicBool::new(false);

fn scr_echoes(test: u8) -> bool {
    unsafe {
        outb(SCR, test);
        if inb(SCR) != test {
            return false;
        }
        outb(SCR, !test);
        inb(SCR) == !test
    }
}

fn ier_echoes() -> bool {
    unsafe {
        outb(IER, 0x0F);
        let ok = inb(IER) == 0x0F;
        outb(IER, 0x00);
        ok
    }
}

fn probe() -> bool {
    unsafe {
        outb(IER, 0x00);
        outb(LCR, 0x80);
        outb(COM1, 0x01);
        outb(IER, 0x00);
        outb(LCR, 0x03);
    }
    if !scr_echoes(0x55) || !scr_echoes(0xAA) || !ier_echoes() {
        crate::kernel::utils::bootlog::log("SERIAL: no usable COM1, diagnostics go to disk only\n");
        return false;
    }
    unsafe {
        outb(FCR, 0xC7);
        outb(MCR, 0x0B);
    }
    true
}

pub fn init() {
    if INITIALIZED.swap(true, Ordering::AcqRel) {
        return;
    }
    PRESENT.store(probe(), Ordering::Release);
}

pub fn is_present() -> bool {
    PRESENT.load(Ordering::Acquire)
}

pub fn write_str(text: &str) {
    if !INITIALIZED.load(Ordering::Acquire) {
        init();
    }
    if !is_present() {
        return;
    }
    for &byte in text.as_bytes() {
        write_byte(byte);
        if byte == b'\n' {
            write_byte(b'\r');
        }
    }
}

fn write_byte(byte: u8) {
    let mut spins = 0u32;
    unsafe {
        while inb(LSR) & THR_EMPTY == 0 && spins < MAX_SPINS {
            spins += 1;
        }
        outb(COM1, byte);
    }
}
