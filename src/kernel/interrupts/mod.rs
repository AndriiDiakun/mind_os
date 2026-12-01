pub mod apic;
pub mod dispatch;
pub mod exceptions;
pub mod gdt;
pub mod idt;
pub mod ioapic;
pub mod pic;

use crate::kernel::drivers::display::FrameBufferConfig;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::serial;
use alloc::format;

pub fn init(fb: FrameBufferConfig, acpi_rsdp: u64) {
    exceptions::set_framebuffer(fb);
    serial::init();
    gdt::init();
    let ready = apic::prepare();
    idt::init();
    bootlog::log(&format!(
        "INT: IDT loaded, vectors: {}\n",
        dispatch::registered().join(", ")
    ));
    pic::init();
    ioapic::set_rsdp(acpi_rsdp);
    if ready && apic::start() {
        x86_64::instructions::interrupts::enable();
        bootlog::log("INT: interrupts enabled (IF=1), APIC timer ticking\n");
    }
}
