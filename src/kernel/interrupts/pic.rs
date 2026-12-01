use crate::kernel::utils::port::outb;
use crate::kernel::utils::bootlog;

const PIC1_CMD: u16 = 0x20;
const PIC1_DATA: u16 = 0x21;
const PIC2_CMD: u16 = 0xA0;
const PIC2_DATA: u16 = 0xA1;

const ICW1_INIT: u8 = 0x11;
const ICW4_8086: u8 = 0x01;
const OCW1_MASK_ALL: u8 = 0xFF;

pub fn init() {
    unsafe {
        outb(PIC1_CMD, ICW1_INIT);
        io_wait();
        outb(PIC2_CMD, ICW1_INIT);
        io_wait();
        outb(PIC1_DATA, 0x20);
        io_wait();
        outb(PIC2_DATA, 0x28);
        io_wait();
        outb(PIC1_DATA, 0x04);
        io_wait();
        outb(PIC2_DATA, 0x02);
        io_wait();
        outb(PIC1_DATA, ICW4_8086);
        io_wait();
        outb(PIC2_DATA, ICW4_8086);
        io_wait();
        outb(PIC1_DATA, OCW1_MASK_ALL);
        outb(PIC2_DATA, OCW1_MASK_ALL);
    }
    bootlog::log("PIC: 8259 remapped to 0x20+0x28, all 15 IRQ lines masked\n");
}

fn io_wait() {
    unsafe { outb(0x80, 0) }
}
