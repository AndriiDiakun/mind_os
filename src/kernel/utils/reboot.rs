use super::acpi;
use super::port::outb;
use core::sync::atomic::{AtomicBool, Ordering};

const FADT_SIGNATURE: u32 = u32::from_le_bytes(*b"FACP");
const FADT_RESET_REG: usize = 114;
const FADT_RESET_VALUE: usize = 126;
const FADT_FLAGS: usize = 110;
const FADT_RESET_SUPPORTED: u32 = 1 << 10;
const GAS_ADDRESS: usize = 4;
const GAS_ASID_IO: u8 = 1;
const GAS_ASID_MEMORY: u8 = 0;

static REQUESTED: AtomicBool = AtomicBool::new(false);

pub fn request() {
    REQUESTED.store(true, Ordering::Release);
}

pub fn take_requested() -> bool {
    REQUESTED.swap(false, Ordering::AcqRel)
}

pub fn reset() -> ! {
    acpi_reset();
    cf9_reset();
    ps2_reset();
    triple_fault();
}

fn acpi_reset() {
    let Some(rsdp) = acpi::rsdp() else {
        return;
    };
    let Some(fadt) = acpi::find_table(rsdp, FADT_SIGNATURE) else {
        return;
    };
    let len = acpi::read_table_u32(fadt, 4) as usize;
    if len < FADT_RESET_VALUE + 1 {
        return;
    }
    if acpi::read_table_u32(fadt, FADT_FLAGS) & FADT_RESET_SUPPORTED == 0 {
        return;
    }
    let asid = acpi::read_table_u8(fadt, FADT_RESET_REG);
    let value = acpi::read_table_u8(fadt, FADT_RESET_VALUE);
    let address = acpi::read_table_u64(fadt, FADT_RESET_REG + GAS_ADDRESS);
    if address == 0 {
        return;
    }
    match asid {
        GAS_ASID_IO => {
            for _ in 0..4 {
                unsafe { outb(address as u16, value) };
                io_wait();
            }
        }
        GAS_ASID_MEMORY => unsafe {
            core::ptr::write_volatile(address as *mut u8, value);
        },
        _ => {}
    }
}

fn cf9_reset() {
    unsafe {
        outb(0xCF9, 0x02);
    }
    io_wait();
    unsafe {
        outb(0xCF9, 0x06);
    }
    io_wait();
    unsafe {
        outb(0xCF9, 0x04);
    }
    io_wait();
}

fn ps2_reset() {
    unsafe {
        outb(0x64, 0xFE);
    }
    io_wait();
}

fn io_wait() {
    for _ in 0..100_000 {
        core::hint::spin_loop();
    }
}

fn triple_fault() -> ! {
    use x86_64::structures::DescriptorTablePointer;
    use x86_64::VirtAddr;
    unsafe { core::arch::asm!("cli", options(nomem, nostack)) };
    let null_idt = DescriptorTablePointer {
        limit: 0,
        base: VirtAddr::zero(),
    };
    unsafe { x86_64::instructions::tables::lidt(&null_idt) };
    unsafe { core::arch::asm!("int3", options(nomem, nostack)) };
    loop {
        core::hint::spin_loop();
    }
}
