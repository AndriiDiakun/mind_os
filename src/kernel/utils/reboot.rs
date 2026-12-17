use super::acpi;
use super::acpi_fadt;
use super::port::{outb, outw};
use alloc::format;
use core::sync::atomic::{AtomicBool, Ordering};
use uefi::table::runtime::{ResetType, VariableAttributes, VariableVendor};
use uefi::Status;

use crate::kernel::install;
use crate::kernel::memory::paging;
use crate::kernel::utils::bootlog;

const FADT_SIGNATURE: u32 = u32::from_le_bytes(*b"FACP");
const FADT_RESET_REG: usize = 114;
const FADT_RESET_VALUE: usize = 126;
const FADT_FLAGS: usize = 110;
const FADT_RESET_SUPPORTED: u32 = 1 << 10;
const GAS_ADDRESS: usize = 4;
const GAS_ASID_IO: u8 = 1;
const GAS_ASID_MEMORY: u8 = 0;
const SLP_TYP_SHIFT: u16 = 10;
const SLP_ENABLE: u16 = 1 << 13;

static REQUESTED: AtomicBool = AtomicBool::new(false);
static RECOVERY_REQUESTED: AtomicBool = AtomicBool::new(false);
static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);
static CLAIMED: AtomicBool = AtomicBool::new(false);

pub fn request() -> bool {
    if !claim() {
        return false;
    }
    RECOVERY_REQUESTED.store(false, Ordering::Release);
    REQUESTED.store(true, Ordering::Release);
    true
}

pub fn requested() -> bool {
    REQUESTED.load(Ordering::Acquire)
}

pub fn request_recovery() -> bool {
    if !claim() {
        return false;
    }
    write_recovery_flag();
    RECOVERY_REQUESTED.store(true, Ordering::Release);
    REQUESTED.store(true, Ordering::Release);
    true
}

pub fn request_shutdown() -> bool {
    if !claim() {
        return false;
    }
    RECOVERY_REQUESTED.store(false, Ordering::Release);
    SHUTDOWN_REQUESTED.store(true, Ordering::Release);
    true
}

pub fn take_shutdown_requested() -> bool {
    SHUTDOWN_REQUESTED.swap(false, Ordering::AcqRel)
}

fn claim() -> bool {
    !CLAIMED.swap(true, Ordering::AcqRel)
}

fn write_recovery_flag() {
    let Some(runtime) = install::runtime() else {
        return;
    };
    let attributes = VariableAttributes::NON_VOLATILE
        | VariableAttributes::BOOTSERVICE_ACCESS
        | VariableAttributes::RUNTIME_ACCESS;
    let _ = runtime.set_variable(
        uefi::cstr16!("MindOsRecovery"),
        &VariableVendor::GLOBAL_VARIABLE,
        attributes,
        &[1u8],
    );
}

pub fn take_requested() -> bool {
    REQUESTED.swap(false, Ordering::AcqRel)
}

pub fn take_recovery_requested() -> bool {
    RECOVERY_REQUESTED.swap(false, Ordering::AcqRel)
}

pub fn reset(save: impl Fn()) -> ! {
    bootlog::log("REBOOT: stage acpi\n");
    save();
    acpi_reset();
    bootlog::log("REBOOT: stage cf9\n");
    save();
    cf9_reset();
    bootlog::log("REBOOT: stage ps2\n");
    save();
    ps2_reset();
    bootlog::log("REBOOT: stage triple fault\n");
    save();
    triple_fault();
}

pub fn power_off(save: impl Fn()) -> ! {
    bootlog::log("SHUTDOWN: requested\n");
    save();
    if acpi_power_off() {
        bootlog::log("SHUTDOWN: stage acpi done\n");
        save();
    } else {
        bootlog::log("SHUTDOWN: acpi unavailable\n");
    }
    bootlog::log("SHUTDOWN: stage uefi\n");
    save();
    uefi_shutdown();
    bootlog::log("SHUTDOWN: stage emulator\n");
    save();
    emulator_power_off();
    bootlog::log("SHUTDOWN: stage halt\n");
    save();
    halt_forever()
}

fn acpi_power_off() -> bool {
    let Some(rsdp) = acpi::rsdp() else {
        return false;
    };
    let Some(fadt) = acpi::find_table(rsdp, FADT_SIGNATURE) else {
        return false;
    };
    let Some((type_a, type_b)) = acpi::s5_types() else {
        bootlog::log("SHUTDOWN: no ACPI _S5\n");
        return false;
    };
    let mut fadt_bytes = [0u8; 92];
    for (offset, byte) in fadt_bytes.iter_mut().enumerate() {
        *byte = acpi::read_table_u8(fadt, offset);
    }
    let Some(port_a) = acpi_fadt::pm1a_cnt_block(&fadt_bytes) else {
        bootlog::log("SHUTDOWN: no PM1a control block\n");
        return false;
    };
    let port_b = acpi_fadt::pm1b_cnt_block(&fadt_bytes);
    bootlog::log(&format!(
        "SHUTDOWN: ACPI _S5 types {:#x}/{:#x}, PM1a {:#x}\n",
        type_a, type_b, port_a
    ));
    unsafe {
        outw(port_a, (type_a as u16 & 0x7) << SLP_TYP_SHIFT | SLP_ENABLE);
    }
    io_wait();
    if let Some(port_b) = port_b {
        if type_b != 0 {
            unsafe {
                outw(port_b, (type_b as u16 & 0x7) << SLP_TYP_SHIFT | SLP_ENABLE);
            }
            io_wait();
        }
    }
    true
}

fn uefi_shutdown() {
    let Some(runtime) = install::runtime() else {
        bootlog::log("SHUTDOWN: no UEFI runtime\n");
        return;
    };
    runtime.reset(ResetType::SHUTDOWN, Status::SUCCESS, None);
}

fn emulator_power_off() {
    unsafe {
        outw(0x604, 0x2000);
        outw(0xB004, 0x2000);
        outw(0x4004, 0x3400);
    }
    io_wait();
}

fn halt_forever() -> ! {
    x86_64::instructions::interrupts::disable();
    loop {
        unsafe {
            core::arch::asm!("hlt");
        }
    }
}

fn acpi_reset() {
    let Some(rsdp) = acpi::rsdp() else {
        bootlog::log("REBOOT: no RSDP\n");
        return;
    };
    let Some(fadt) = acpi::find_table(rsdp, FADT_SIGNATURE) else {
        bootlog::log("REBOOT: no FADT\n");
        return;
    };
    let len = acpi::read_table_u32(fadt, 4) as usize;
    if len < FADT_RESET_VALUE + 1 {
        return;
    }
    let flags = acpi::read_table_u32(fadt, FADT_FLAGS);
    if flags & FADT_RESET_SUPPORTED == 0 {
        bootlog::log("REBOOT: FADT reset not supported\n");
        return;
    }
    let asid = acpi::read_table_u8(fadt, FADT_RESET_REG);
    let value = acpi::read_table_u8(fadt, FADT_RESET_VALUE);
    let address = acpi::read_table_u64(fadt, FADT_RESET_REG + GAS_ADDRESS);
    bootlog::log(&format!(
        "REBOOT: FADT reset asid {} addr {:#x} value {:#x}\n",
        asid, address, value
    ));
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
        GAS_ASID_MEMORY => {
            if !paging::ensure_device_range(address, 1) {
                bootlog::log("REBOOT: reset register is not mappable\n");
                return;
            }
            unsafe {
                core::ptr::write_volatile(address as *mut u8, value);
            }
        }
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
