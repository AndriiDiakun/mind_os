use alloc::vec::Vec;
use core::ptr::write_volatile;
use crate::kernel::interrupts::apic;
use crate::kernel::memory::paging;
use crate::kernel::utils::acpi;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::port::{inl, outl};

use super::i2c;
use super::pci_caps;

const CONFIG_ADDRESS: u16 = 0xCF8;
const CONFIG_DATA: u16 = 0xCFC;

const CLASS_MASS_STORAGE: u8 = 0x01;
const SUBCLASS_SATA: u8 = 0x06;
const PROG_IF_AHCI: u8 = 0x01;
const SUBCLASS_NVM: u8 = 0x08;
const PROG_IF_NVME: u8 = 0x02;

const CMD_REGISTER: u8 = 0x04;
const CMD_MEMORY_SPACE: u16 = 0x0002;
const CMD_IO_SPACE: u16 = 0x0001;
const CMD_BUS_MASTER: u16 = 0x0004;
const CMD_INTX_DISABLE: u16 = 0x0400;

const CAP_POINTER: u8 = 0x34;
const CAP_MSI: u8 = 0x05;
const CAP_MSIX: u8 = 0x11;
const MSI_ENABLE: u16 = 1;
const MSIX_ENABLE: u16 = 1 << 15;
const MSI_ADDRESS_BASE: u32 = 0xFEE0_0000;

const CLASS_BRIDGE: u8 = 0x06;
const SUBCLASS_PCI_BRIDGE: u8 = 0x04;
const BRIDGE_SECONDARY_BUS: u8 = 0x19;
const MAX_BUSES: usize = 16;

const CLASS_USB: u8 = 0x0C;
const SUBCLASS_USB: u8 = 0x03;
const PROG_IF_UHCI: u8 = 0x00;
const PROG_IF_OHCI: u8 = 0x10;
const PROG_IF_EHCI: u8 = 0x20;
const PROG_IF_XHCI: u8 = 0x30;

const CLASS_SIGNAL_PROCESSING: u8 = 0x11;
const CLASS_SERIAL_BUS: u8 = 0x0C;
const SUBCLASS_OTHER: u8 = 0x80;
const CAP_POWER_MANAGEMENT: u8 = 0x01;
const PM_CONTROL_STATUS: u8 = 4;
const PM_STATE_MASK: u16 = 0x0003;
const VENDOR_INTEL: u16 = 0x8086;
const DESIGNWARE_CON_REG: u32 = 0x00;
const DESIGNWARE_CON_VALID_BITS: u32 = 0x7FF;

#[inline(always)]
fn address(bus: u8, device: u8, function: u8, offset: u8) -> u32 {
    0x8000_0000
        | ((bus as u32) << 16)
        | ((device as u32) << 11)
        | ((function as u32) << 8)
        | ((offset & 0xFC) as u32)
}

pub(crate) fn read_config_u32(bus: u8, device: u8, function: u8, offset: u8) -> u32 {
    unsafe {
        outl(CONFIG_ADDRESS, address(bus, device, function, offset));
        inl(CONFIG_DATA)
    }
}

pub(crate) fn write_config_u32(bus: u8, device: u8, function: u8, offset: u8, value: u32) {
    unsafe {
        outl(CONFIG_ADDRESS, address(bus, device, function, offset));
        outl(CONFIG_DATA, value);
    }
}

fn read_config_u16(bus: u8, device: u8, function: u8, offset: u8) -> u16 {
    let word = read_config_u32(bus, device, function, offset);
    ((word >> (((offset & 2) as u32) * 8)) & 0xFFFF) as u16
}

fn write_config_u16(bus: u8, device: u8, function: u8, offset: u8, value: u16) {
    let aligned = offset & 0xFC;
    let word = read_config_u32(bus, device, function, aligned);
    let shift = ((offset & 2) as u32) * 8;
    let updated = (word & !(0xFFFF << shift)) | ((value as u32) << shift);
    write_config_u32(bus, device, function, aligned, updated);
}

fn read_config_u8(bus: u8, device: u8, function: u8, offset: u8) -> u8 {
    let word = read_config_u32(bus, device, function, offset);
    ((word >> (((offset & 3) as u32) * 8)) & 0xFF) as u8
}

fn find_capability(bus: u8, device: u8, function: u8, cap_id: u8) -> Option<u8> {
    let mut visited = 0u64;
    let mut raw = read_config_u8(bus, device, function, CAP_POINTER);
    loop {
        let offset = pci_caps::next_offset(raw, &mut visited)?;
        let header = read_config_u16(bus, device, function, offset);
        if header as u8 == cap_id {
            return Some(offset);
        }
        raw = (header >> 8) as u8;
    }
}

fn msi_address() -> u32 {
    MSI_ADDRESS_BASE | ((apic::lapic_id() as u32) << 12)
}

impl AhciController {
    pub fn enable_msi(&self, vector: u8) -> bool {
        let Some(offset) = find_capability(self.bus, self.device, self.function, CAP_MSI) else {
            return false;
        };
        let Some(control_offset) = offset.checked_add(2) else {
            return false;
        };
        let Some(address_offset) = offset.checked_add(4) else {
            return false;
        };
        let control = read_config_u16(self.bus, self.device, self.function, control_offset);
        if control & 0x8000 != 0 {
            return false;
        }
        write_config_u32(self.bus, self.device, self.function, address_offset, msi_address());
        let data_offset = if control & (1 << 7) != 0 {
            let Some(high_offset) = address_offset.checked_add(4) else {
                return false;
            };
            write_config_u32(self.bus, self.device, self.function, high_offset, 0);
            let Some(data_offset) = high_offset.checked_add(4) else {
                return false;
            };
            data_offset
        } else {
            let Some(data_offset) = address_offset.checked_add(4) else {
                return false;
            };
            data_offset
        };
        write_config_u16(self.bus, self.device, self.function, data_offset, vector as u16);
        write_config_u16(self.bus, self.device, self.function, control_offset, control | MSI_ENABLE);
        let command = read_config_u16(self.bus, self.device, self.function, CMD_REGISTER);
        write_config_u16(self.bus, self.device, self.function, CMD_REGISTER, command | CMD_INTX_DISABLE);
        true
    }
}

impl NvmeController {
    pub fn enable_msix(&self, vector: u8) -> bool {
        let Some(offset) = find_capability(self.bus, self.device, self.function, CAP_MSIX) else {
            return false;
        };
        let Some(control_offset) = offset.checked_add(2) else {
            return false;
        };
        let Some(table_offset) = offset.checked_add(4) else {
            return false;
        };
        let control = read_config_u16(self.bus, self.device, self.function, control_offset);
        if control & MSIX_ENABLE != 0 {
            return false;
        }
        let table = read_config_u32(self.bus, self.device, self.function, table_offset);
        if table & 0x7 != 0 {
            return false;
        }
        let table_base = (self.bar0 + ((table & 0xFFFF_FFF8) as u64)) as *mut u32;
        unsafe {
            write_volatile(table_base, msi_address());
            write_volatile(table_base.add(1), 0);
            write_volatile(table_base.add(2), vector as u32);
            write_volatile(table_base.add(3), 0);
        }
        write_config_u16(self.bus, self.device, self.function, control_offset, control | MSIX_ENABLE);
        let command = read_config_u16(self.bus, self.device, self.function, CMD_REGISTER);
        write_config_u16(self.bus, self.device, self.function, CMD_REGISTER, command | CMD_INTX_DISABLE);
        true
    }
}

pub struct AhciController {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
    pub abar: u64,
}

pub struct NvmeController {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
    pub bar0: u64,
}

fn class_triple(bus: u8, device: u8, function: u8) -> Option<(u8, u8, u8)> {
    let vendor = read_config_u16(bus, device, function, 0);
    if vendor == 0xFFFF {
        return None;
    }
    let revision = read_config_u32(bus, device, function, 0x08);
    Some(((revision >> 24) as u8, (revision >> 16) as u8, (revision >> 8) as u8))
}

fn ensure_command_bits(bus: u8, device: u8, function: u8, bits: u16) {
    let command = read_config_u16(bus, device, function, CMD_REGISTER);
    let wanted = command | bits;
    if wanted == command {
        return;
    }
    write_config_u16(bus, device, function, CMD_REGISTER, wanted);
    bootlog::log(&alloc::format!(
        "PCI: {}:{:02X}.{} command {:#06x} -> {:#06x}\n",
        bus,
        device,
        function,
        command,
        wanted
    ));
}

fn ensure_memory_decode(bus: u8, device: u8, function: u8) {
    ensure_command_bits(bus, device, function, CMD_MEMORY_SPACE | CMD_BUS_MASTER);
}

fn ensure_io_decode(bus: u8, device: u8, function: u8) {
    ensure_command_bits(bus, device, function, CMD_IO_SPACE | CMD_BUS_MASTER);
}

fn log_mass_storage_miss(bus: u8, device: u8, function: u8, subclass: u8, prog_if: u8) {
    bootlog::log(&alloc::format!(
        "PCI: mass-storage {}:{:02X}.{} NOT matched: subclass {:#04x}, prog_if {:#04x}\n",
        bus,
        device,
        function,
        subclass,
        prog_if
    ));
}

fn probe_ahci(bus: u8, device: u8, function: u8) -> Option<AhciController> {
    let (class, subclass, prog_if) = class_triple(bus, device, function)?;
    if class != CLASS_MASS_STORAGE {
        return None;
    }
    if subclass != SUBCLASS_SATA || prog_if != PROG_IF_AHCI {
        if subclass != SUBCLASS_NVM {
            log_mass_storage_miss(bus, device, function, subclass, prog_if);
        }
        return None;
    }
    let bar = read_bar(bus, device, function, 0x24);
    let mut abar = if bar.is_io { 0 } else { bar.address };
    let mut appeared = false;
    if abar == 0 {
        ensure_memory_decode(bus, device, function);
        let recheck = read_bar(bus, device, function, 0x24);
        abar = if recheck.is_io { 0 } else { recheck.address };
        appeared = abar != 0;
    }
    if abar == 0 {
        bootlog::log(&alloc::format!(
            "PCI: AHCI {}:{:02X}.{} has no ABAR\n",
            bus,
            device,
            function
        ));
        return None;
    }
    if !ensure_mmio(abar) {
        bootlog::log(&alloc::format!(
            "PCI: AHCI {}:{:02X}.{} ABAR {:#x} cannot be mapped\n",
            bus,
            device,
            function,
            abar
        ));
        return None;
    }
    ensure_memory_decode(bus, device, function);
    if appeared {
        bootlog::log(&alloc::format!(
            "PCI: AHCI {}:{:02X}.{} ABAR appeared after enabling memory decode ({:#x})\n",
            bus,
            device,
            function,
            abar
        ));
    } else {
        bootlog::log(&alloc::format!(
            "PCI: AHCI controller {}:{:02X}.{}, ABAR {:#x}\n",
            bus,
            device,
            function,
            abar
        ));
    }
    Some(AhciController { bus, device, function, abar })
}

#[derive(Clone, Copy)]
struct Bar {
    address: u64,
    is_io: bool,
}

impl Bar {
    fn ensure_mapped(self) -> Option<u64> {
        if self.is_io || ensure_mmio(self.address) {
            Some(self.address)
        } else {
            None
        }
    }

    fn ensure_memory_mapped(self) -> Option<u64> {
        if self.is_io {
            None
        } else {
            self.ensure_mapped()
        }
    }
}

fn read_bar(bus: u8, device: u8, function: u8, offset: u8) -> Bar {
    let low = read_config_u32(bus, device, function, offset);
    let mut address = (low & 0xFFFF_FFF0) as u64;
    let is_io = low & 1 != 0;
    if !is_io && low & 0x6 == 0x4 {
        let high = read_config_u32(bus, device, function, offset + 4);
        address |= (high as u64) << 32;
    }
    Bar { address, is_io }
}

fn ensure_mmio(base: u64) -> bool {
    base != 0
        && paging::ensure_device_range(base, paging::layout::MMIO_ENSURE_BYTES)
}

fn probe_nvme(bus: u8, device: u8, function: u8) -> Option<NvmeController> {
    let (class, subclass, prog_if) = class_triple(bus, device, function)?;
    if class != CLASS_MASS_STORAGE {
        return None;
    }
    if subclass != SUBCLASS_NVM || prog_if != PROG_IF_NVME {
        if subclass == SUBCLASS_NVM {
            log_mass_storage_miss(bus, device, function, subclass, prog_if);
        }
        return None;
    }
    let bar0 = read_bar(bus, device, function, 0x10);
    if bar0.address == 0 {
        ensure_memory_decode(bus, device, function);
        let recheck = read_bar(bus, device, function, 0x10);
        if recheck.address == 0 {
            bootlog::log(&alloc::format!(
                "PCI: NVMe {}:{:02X}.{} has no BAR\n",
                bus,
                device,
                function
            ));
            return None;
        }
        let Some(bar0) = recheck.ensure_memory_mapped() else {
            bootlog::log(&alloc::format!(
                "PCI: NVMe {}:{:02X}.{} BAR cannot be mapped\n",
                bus,
                device,
                function
            ));
            return None;
        };
        bootlog::log(&alloc::format!(
            "PCI: NVMe {}:{:02X}.{} BAR appeared after enabling memory decode ({:#x})\n",
            bus,
            device,
            function,
            bar0
        ));
        return Some(NvmeController { bus, device, function, bar0 });
    }
    ensure_memory_decode(bus, device, function);
    let Some(bar0) = bar0.ensure_memory_mapped() else {
        bootlog::log(&alloc::format!(
            "PCI: NVMe {}:{:02X}.{} BAR cannot be mapped\n",
            bus,
            device,
            function
        ));
        return None;
    };
    bootlog::log(&alloc::format!(
        "PCI: NVMe controller {}:{:02X}.{}, BAR {:#x}\n",
        bus,
        device,
        function,
        bar0
    ));
    Some(NvmeController { bus, device, function, bar0 })
}

pub struct UsbController {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
    pub kind: UsbKind,
    pub base: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UsbKind {
    Uhci,
    Ohci,
    Ehci,
    Xhci,
}

impl UsbKind {
    pub fn name(self) -> &'static str {
        match self {
            UsbKind::Uhci => "UHCI",
            UsbKind::Ohci => "OHCI",
            UsbKind::Ehci => "EHCI",
            UsbKind::Xhci => "xHCI",
        }
    }
}

fn probe_usb(bus: u8, device: u8, function: u8) -> Option<UsbController> {
    let (class, subclass, prog_if) = class_triple(bus, device, function)?;
    if class != CLASS_USB || subclass != SUBCLASS_USB {
        return None;
    }
    let kind = match prog_if {
        PROG_IF_UHCI => UsbKind::Uhci,
        PROG_IF_OHCI => UsbKind::Ohci,
        PROG_IF_EHCI => UsbKind::Ehci,
        PROG_IF_XHCI => UsbKind::Xhci,
        _ => {
            bootlog::log(&alloc::format!(
                "USB: {}:{:02X}.{} unknown prog_if {:#04x}\n",
                bus,
                device,
                function,
                prog_if
            ));
            return None;
        }
    };
    let bar_offset = if kind == UsbKind::Uhci { 0x20 } else { 0x10 };
    let bar = read_bar(bus, device, function, bar_offset);
    if bar.address == 0 {
        ensure_memory_decode(bus, device, function);
        let recheck = read_bar(bus, device, function, bar_offset);
        if recheck.address == 0 {
            bootlog::log(&alloc::format!(
                "USB: {} {}:{:02X}.{} has no BAR\n",
                kind.name(),
                bus,
                device,
                function
            ));
            return None;
        }
        let mapped = if kind == UsbKind::Uhci {
            recheck.ensure_mapped()
        } else {
            recheck.ensure_memory_mapped()
        };
        let Some(base) = mapped else {
            bootlog::log(&alloc::format!(
                "USB: {} {}:{:02X}.{} BAR cannot be mapped\n",
                kind.name(),
                bus,
                device,
                function
            ));
            return None;
        };
        bootlog::log(&alloc::format!(
            "USB: {} {}:{:02X}.{} BAR appeared after enabling memory decode ({:#x})\n",
            kind.name(),
            bus,
            device,
            function,
            base
        ));
        return Some(UsbController { bus, device, function, kind, base });
    }
    ensure_memory_decode(bus, device, function);
    if kind == UsbKind::Uhci {
        ensure_io_decode(bus, device, function);
    }
    let mapped = if kind == UsbKind::Uhci {
        bar.ensure_mapped()
    } else {
        bar.ensure_memory_mapped()
    };
    let Some(base) = mapped else {
        bootlog::log(&alloc::format!(
            "USB: {} {}:{:02X}.{} BAR cannot be mapped\n",
            kind.name(),
            bus,
            device,
            function
        ));
        return None;
    };
    let command = read_config_u16(bus, device, function, CMD_REGISTER);
    bootlog::log(&alloc::format!(
        "PCI: USB {} {}:{:02X}.{} command {:#06x}\n",
        kind.name(),
        bus,
        device,
        function,
        command
    ));
    Some(UsbController { bus, device, function, kind, base })
}

pub fn find_usb_controllers() -> Vec<UsbController> {
    let mut controllers = Vec::new();
    for_each_function(|bus, device, function| {
        if let Some(controller) = probe_usb(bus, device, function) {
            controllers.push(controller);
        }
    });
    for controller in &controllers {
        bootlog::log(&alloc::format!(
            "USB: {} controller {}:{:02X}.{}, base {:#x}\n",
            controller.kind.name(),
            controller.bus,
            controller.device,
            controller.function,
            controller.base
        ));
    }
    controllers
}

fn for_each_function(mut probe: impl FnMut(u8, u8, u8)) {
    let mut buses = Vec::new();
    let mut visited = Vec::new();
    buses.push(0);
    visited.push(0);
    let mut index = 0;
    while index < buses.len() {
        let bus = buses[index];
        index += 1;
        scan_bus(bus, &mut buses, &mut visited, &mut probe);
    }
}

fn scan_bus(
    bus: u8,
    buses: &mut Vec<u8>,
    visited: &mut Vec<u8>,
    probe: &mut impl FnMut(u8, u8, u8),
) {
    for device in 0..32u8 {
        for function in 0..8u8 {
            if let Some((class, subclass, _)) = class_triple(bus, device, function) {
                if class == CLASS_BRIDGE && subclass == SUBCLASS_PCI_BRIDGE {
                    let secondary = read_config_u8(bus, device, function, BRIDGE_SECONDARY_BUS);
                    if secondary != 0
                        && secondary != 0xFF
                        && !visited.contains(&secondary)
                        && buses.len() < MAX_BUSES
                    {
                        bootlog::log(&alloc::format!(
                            "PCI: bridge {}:{:02X}.{} -> bus {}\n",
                            bus,
                            device,
                            function,
                            secondary
                        ));
                        visited.push(secondary);
                        buses.push(secondary);
                    }
                }
            }
            probe(bus, device, function);
        }
    }
}

pub fn find_ahci_controllers() -> Vec<AhciController> {
    let mut controllers = Vec::new();
    for_each_function(|bus, device, function| {
        if let Some(controller) = probe_ahci(bus, device, function) {
            controllers.push(controller);
        }
    });
    controllers
}

pub fn find_nvme_controllers() -> Vec<NvmeController> {
    let mut controllers = Vec::new();
    for_each_function(|bus, device, function| {
        if let Some(controller) = probe_nvme(bus, device, function) {
            controllers.push(controller);
        }
    });
    controllers
}

pub struct I2cController {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
    pub bar: u64,
    pub addresses: Vec<u8>,
}

fn ensure_d0(bus: u8, device: u8, function: u8) {
    let Some(offset) = find_capability(bus, device, function, CAP_POWER_MANAGEMENT) else {
        return;
    };
    let Some(control_offset) = offset.checked_add(PM_CONTROL_STATUS) else {
        return;
    };
    let control = read_config_u16(bus, device, function, control_offset);
    if control & PM_STATE_MASK == 0 {
        return;
    }
    write_config_u16(
        bus,
        device,
        function,
        control_offset,
        control & !PM_STATE_MASK,
    );
    bootlog::log(&alloc::format!(
        "PCI: I2C {}:{:02X}.{} power state {:#06x} -> D0\n",
        bus,
        device,
        function,
        control & PM_STATE_MASK
    ));
    for _ in 0..1_000 {
        let current = read_config_u16(bus, device, function, control_offset);
        if current & PM_STATE_MASK == 0 {
            return;
        }
        core::hint::spin_loop();
    }
}

fn read_mmio_u32(address: u64) -> u32 {
    unsafe { core::ptr::read_volatile(address as *const u32) }
}

fn probe_i2c(
    bus: u8,
    device: u8,
    function: u8,
    source: Option<&acpi::I2cSource>,
    addresses: Vec<u8>,
    progress: &mut dyn FnMut(),
) -> Option<I2cController> {
    let (class, subclass, programming) = class_triple(bus, device, function)?;
    let candidate = subclass == SUBCLASS_OTHER
        && (class == CLASS_SIGNAL_PROCESSING || class == CLASS_SERIAL_BUS);
    if !candidate {
        if class == CLASS_SERIAL_BUS && subclass != SUBCLASS_USB {
            bootlog::log(&alloc::format!(
                "I2C: {}:{:02X}.{} serial bus {:#04x}/{:#04x} prog {:#04x} skipped\n",
                bus,
                device,
                function,
                class,
                subclass,
                programming
            ));
        }
        return None;
    }
    if read_config_u32(bus, device, function, 0x10) & 0x1 != 0 {
        bootlog::log(&alloc::format!(
            "I2C: {}:{:02X}.{} uses port I/O, skipped\n",
            bus,
            device,
            function
        ));
        return None;
    }
    bootlog::log(&alloc::format!(
        "I2C: {}:{:02X}.{} candidate, reading BAR\n",
        bus,
        device,
        function
    ));
    progress();
    let mut bar = read_bar(bus, device, function, 0x10);
    progress();
    if bar.address == 0 {
        ensure_memory_decode(bus, device, function);
        bar = read_bar(bus, device, function, 0x10);
        if bar.address == 0 {
            bootlog::log(&alloc::format!(
                "I2C: {}:{:02X}.{} has no memory BAR\n",
                bus,
                device,
                function
            ));
            return None;
        }
    }
    let Some(bar) = bar.ensure_memory_mapped() else {
        bootlog::log(&alloc::format!(
            "I2C: {}:{:02X}.{} BAR cannot be mapped\n",
            bus,
            device,
            function
        ));
        return None;
    };
    progress();
    ensure_memory_decode(bus, device, function);
    ensure_d0(bus, device, function);
    progress();
    bootlog::log(&alloc::format!(
        "I2C: {}:{:02X}.{} BAR {:#x}, memory decode and power ready\n",
        bus,
        device,
        function,
        bar
    ));
    progress();
    let vendor = read_config_u16(bus, device, function, 0);
    let mut component = read_mmio_u32(bar + u64::from(i2c::DESIGNWARE_COMPONENT_REG));
    if let Some(source) = source {
        let caps = i2c::lpss::caps(bar);
        bootlog::log(&alloc::format!(
            "I2C: {}:{:02X}.{} ACPI device \"{}\", controller \"{}\", vendor {:#06x}, LPSS caps {:#010x} type {}, component {:#010x}\n",
            bus,
            device,
            function,
            source.device,
            source.controller.as_deref().unwrap_or("none"),
            vendor,
            caps.raw,
            caps.device_type(),
            component
        ));
        progress();
        if component != i2c::DESIGNWARE_COMPONENT {
            if vendor != VENDOR_INTEL || !caps.is_i2c() {
                bootlog::log(&alloc::format!(
                    "I2C: {}:{:02X}.{} not DesignWare, LPSS reset skipped (vendor {:#06x}, type {})\n",
                    bus,
                    device,
                    function,
                    vendor,
                    caps.device_type()
                ));
            } else {
                component = i2c::lpss::bring_up(bar);
                bootlog::log(&alloc::format!(
                    "I2C: {}:{:02X}.{} component {:#010x} after LPSS reset\n",
                    bus,
                    device,
                    function,
                    component
                ));
                progress();
            }
        }
    } else {
        bootlog::log(&alloc::format!(
            "I2C: {}:{:02X}.{} component {:#010x}\n",
            bus,
            device,
            function,
            component
        ));
        progress();
    }
    if component != i2c::DESIGNWARE_COMPONENT {
        bootlog::log(&alloc::format!(
            "I2C: {}:{:02X}.{} BAR {:#x} component {:#010x} is not DesignWare\n",
            bus,
            device,
            function,
            bar,
            component
        ));
        return None;
    }
    let control = read_mmio_u32(bar + u64::from(DESIGNWARE_CON_REG));
    bootlog::log(&alloc::format!(
        "I2C: {}:{:02X}.{} control {:#010x}\n",
        bus,
        device,
        function,
        control
    ));
    progress();
    if control & !DESIGNWARE_CON_VALID_BITS != 0 {
        bootlog::log(&alloc::format!(
            "I2C: {}:{:02X}.{} BAR {:#x} looks like another DesignWare block (con {:#010x})\n",
            bus,
            device,
            function,
            bar,
            control
        ));
        return None;
    }
    if let Some(source) = source {
        let inside = source.memory.iter().any(|(base, size)| {
            bar >= *base && bar < base.saturating_add(*size)
        });
        if !source.memory.is_empty() && !inside {
            bootlog::log(&alloc::format!(
                "I2C: {}:{:02X}.{} BAR {:#x} outside ACPI _CRS memory range(s) of controller \"{}\"\n",
                bus,
                device,
                function,
                bar,
                source.controller.as_deref().unwrap_or("none")
            ));
        }
    }
    bootlog::log(&alloc::format!(
        "I2C: controller {}:{:02X}.{}, BAR {:#x}, ACPI controller \"{}\", address candidate(s) {} [{}]\n",
        bus,
        device,
        function,
        bar,
        source
            .and_then(|item| item.controller.as_deref())
            .unwrap_or("none"),
        addresses.len(),
        address_list(&addresses)
    ));
    Some(I2cController {
        bus,
        device,
        function,
        bar,
        addresses,
    })
}

fn scan_i2c_controllers(progress: &mut dyn FnMut()) -> Vec<I2cController> {
    let mut controllers = Vec::new();
    for_each_function(|bus, device, function| {
        if let Some(controller) =
            probe_i2c(bus, device, function, None, Vec::new(), &mut *progress)
        {
            controllers.push(controller);
        }
    });
    controllers
}

pub fn find_i2c_controllers(
    sources: &[acpi::I2cSource],
    progress: &mut dyn FnMut(),
) -> Vec<I2cController> {
    if sources.is_empty() {
        return scan_i2c_controllers(progress);
    }
    let mut controllers = Vec::new();
    let mut matched = Vec::new();
    matched.resize(sources.len(), false);
    for_each_function(|bus, device, function| {
        let mut indices = Vec::new();
        for (index, source) in sources.iter().enumerate() {
            if source.location() == Some((device, function)) {
                indices.push(index);
            }
        }
        if indices.is_empty() {
            return;
        }
        let mut addresses = Vec::new();
        for &index in &indices {
            for &address in &sources[index].addresses {
                if !addresses.contains(&address) {
                    addresses.push(address);
                }
            }
        }
        let source = &sources[indices[0]];
        if let Some(controller) =
            probe_i2c(bus, device, function, Some(source), addresses, &mut *progress)
        {
            for &index in &indices {
                matched[index] = true;
            }
            controllers.push(controller);
        }
    });
    let unmatched = matched.iter().filter(|value| !**value).count();
    if unmatched > 0 {
        bootlog::log(&alloc::format!(
            "I2C: {} ACPI source(s) without matching PCI function\n",
            unmatched
        ));
    }
    if controllers.is_empty() {
        bootlog::log("I2C: ACPI mapping produced no controller, scanning all serial bus functions\n");
        return scan_i2c_controllers(progress);
    }
    controllers
}

fn address_list(addresses: &[u8]) -> alloc::string::String {
    let mut text = alloc::string::String::new();
    for (index, address) in addresses.iter().enumerate() {
        if index > 0 {
            text.push_str(", ");
        }
        text.push_str(&alloc::format!("{:#04x}", address));
    }
    text
}
