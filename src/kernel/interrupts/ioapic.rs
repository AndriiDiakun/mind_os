use super::apic;
use crate::kernel::utils::{acpi, acpi_table, bootlog};
use crate::kernel::utils::sync::SpinMutex;
use alloc::format;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

const IORESEL: usize = 0x00;
const IOWIN: usize = 0x10;
const MASKED_BIT: u32 = 1 << 15;
const ACTIVE_LOW_BIT: u32 = 1 << 13;
const LEVEL_BIT: u32 = 1 << 14;
const NO_GSI: u32 = u32::MAX;

const RTE_BASE: u32 = 0x10;
const IOAPIC_VER: u32 = 0x01;

static BASE: AtomicUsize = AtomicUsize::new(0);
static GSI_BASE: AtomicU32 = AtomicU32::new(0);
static ENTRIES: AtomicU32 = AtomicU32::new(0);
static OVERRIDES: SpinMutex<[GsiOverride; 16]> = SpinMutex::new([GsiOverride(NO_GSI, 0); 16]);

#[derive(Clone, Copy)]
struct GsiOverride(u32, u16);

impl GsiOverride {
    const fn new(gsi: u32, flags: u16) -> Self {
        Self(gsi, flags)
    }
}

fn ioreg(offset: usize) -> *mut u32 {
    let base = BASE.load(Ordering::Relaxed);
    (base + offset) as *mut u32
}

const MADT_SIGNATURE: u32 = u32::from_le_bytes(*b"APIC");
const MADT_ENTRIES_OFFSET: usize = 44;

fn parse_madt(madt: u64) -> bool {
    let Some(len) = acpi::table_length(acpi::read_table_u32(madt, 4), MADT_ENTRIES_OFFSET) else {
        return false;
    };
    let mut offset = MADT_ENTRIES_OFFSET;
    let mut ioapic_found = false;
    while acpi_table::entry_end(offset, 2, len).is_some() {
        let entry_type = acpi::read_table_u8(madt, offset);
        let entry_len = acpi::read_table_u8(madt, offset + 1) as usize;
        if entry_len < 2 {
            break;
        }
        let Some(next) = acpi_table::entry_end(offset, entry_len, len) else {
            break;
        };
        let entry = madt + offset as u64;
        match entry_type {
            1 if !ioapic_found && entry_len >= 12 => {
                BASE.store(acpi::read_table_u32(entry, 4) as usize, Ordering::Relaxed);
                GSI_BASE.store(acpi::read_table_u32(entry, 8), Ordering::Relaxed);
                ioapic_found = true;
            }
            2 if entry_len >= 10 => {
                let irq = acpi::read_table_u8(entry, 2) as usize;
                let gsi = acpi::read_table_u32(entry, 4);
                let flags = acpi::read_table_u16(entry, 8);
                if irq < 16 {
                    OVERRIDES.lock()[irq] = GsiOverride::new(gsi, flags);
                }
            }
            _ => {}
        }
        offset = next;
    }
    ioapic_found && BASE.load(Ordering::Relaxed) != 0
}

pub fn set_rsdp(addr: u64) {
    acpi::set_rsdp(addr);
}

pub fn init() -> bool {
    let rsdp = match acpi::rsdp() {
        Some(addr) => addr,
        None => {
            bootlog::log("IOAPIC: RSDP not found, interrupt routing disabled\n");
            return false;
        }
    };
    let madt = match acpi::find_table(rsdp, MADT_SIGNATURE) {
        Some(addr) => addr,
        None => {
            bootlog::log("IOAPIC: MADT not found, interrupt routing disabled\n");
            return false;
        }
    };
    if !parse_madt(madt) {
        bootlog::log("IOAPIC: no IOAPIC entry in MADT, interrupt routing disabled\n");
        return false;
    }
    let base = BASE.load(Ordering::Relaxed) as u64;
    if !crate::kernel::memory::paging::ensure_device_range(base, 4096) {
        bootlog::log("IOAPIC: controller page cannot be mapped uncached, interrupt routing disabled\n");
        return false;
    }
    unsafe {
        write_volatile(ioreg(IORESEL), IOAPIC_VER);
        let version = read_volatile(ioreg(IOWIN));
        ENTRIES.store((version >> 16) + 1, Ordering::Relaxed);
    }
    bootlog::log(&format!(
        "IOAPIC: base={:#x} gsi_base={} entries={} mode=madt\n",
        BASE.load(Ordering::Relaxed),
        GSI_BASE.load(Ordering::Relaxed),
        ENTRIES.load(Ordering::Relaxed)
    ));
    true
}

fn override_for(irq: u8) -> (u32, u16) {
    let guard = OVERRIDES.lock();
    let slot = &guard[irq as usize];
    if slot.0 == NO_GSI {
        (u32::from(irq), 0)
    } else {
        (slot.0, slot.1)
    }
}

pub fn redirect(irq: u8, vector: u8) -> bool {
    let base = BASE.load(Ordering::Relaxed);
    if base == 0 {
        return false;
    }
    let (gsi, flags) = override_for(irq);
    let index = gsi.wrapping_sub(GSI_BASE.load(Ordering::Relaxed));
    if index >= ENTRIES.load(Ordering::Relaxed) {
        return false;
    }
    let mut low = u32::from(vector);
    if flags & 0b10 != 0 {
        low |= ACTIVE_LOW_BIT;
    }
    if flags & 0b1000 != 0 {
        low |= LEVEL_BIT;
    }
    let high = u32::from(apic::lapic_id()) << 24;
    unsafe {
        write_volatile(ioreg(IORESEL), RTE_BASE + index * 2);
        write_volatile(ioreg(IOWIN), low);
        write_volatile(ioreg(IORESEL), RTE_BASE + index * 2 + 1);
        write_volatile(ioreg(IOWIN), high);
    }
    true
}

#[allow(dead_code)]
pub fn mask(irq: u8, masked: bool) {
    let (gsi, _) = override_for(irq);
    let index = gsi.wrapping_sub(GSI_BASE.load(Ordering::Relaxed));
    if index >= ENTRIES.load(Ordering::Relaxed) {
        return;
    }
    unsafe {
        write_volatile(ioreg(IORESEL), index * 2);
        let mut low = read_volatile(ioreg(IOWIN));
        if masked {
            low |= MASKED_BIT;
        } else {
            low &= !MASKED_BIT;
        }
        write_volatile(ioreg(IOWIN), low);
    }
}
