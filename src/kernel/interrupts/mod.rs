pub mod apic;
pub mod dispatch;
pub mod exceptions;
pub mod gdt;
pub mod idt;
pub mod ioapic;
pub mod pic;
pub mod preempt;
pub mod smp;

use crate::kernel::drivers::display::FrameBufferConfig;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::serial;
use crate::kernel::utils::timer;
use alloc::format;

pub fn init(fb: FrameBufferConfig, acpi_rsdp: u64) {
    exceptions::set_framebuffer(fb);
    serial::init();
    gdt::init();
    if let Some(selectors) = gdt::selectors() {
        match crate::kernel::user::syscall::init(selectors) {
            Ok(()) => bootlog::log("SYSCALL: fast entry armed (STAR/LSTAR/SFMASK, EFER.SCE)\n"),
            Err(error) => bootlog::log(&format!("SYSCALL: {}\n", error)),
        }
    }
    let ready = apic::prepare();
    idt::init();
    let preempt = ready && preempt::install();
    bootlog::log(&format!(
        "INT: IDT loaded, vectors: {}\n",
        dispatch::registered().join(", ")
    ));
    if preempt {
        bootlog::log(&format!(
            "INT: timer preemption armed, quantum {} tick(s)\n",
            crate::kernel::user::config::SCHED_QUANTUM_TICKS
        ));
    }
    pic::init();
    ioapic::set_rsdp(acpi_rsdp);
    if ready && apic::start() {
        x86_64::instructions::interrupts::enable();
        if apic::verify() {
            timer::set_ticking(true);
            bootlog::log("INT: interrupts enabled (IF=1), APIC timer ticking\n");
        } else {
            bootlog::log("INT: APIC timer programmed but no ticks observed, TSC clock keeps time\n");
        }
    } else {
        bootlog::log("INT: interrupts stay disabled, APIC timer unavailable\n");
    }
}
