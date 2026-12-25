use core::ptr::read_volatile;
use core::sync::atomic::{AtomicU64, Ordering};

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::kernel::memory;
use super::{acpi_fadt, acpi_i2c, acpi_table, aml, bootlog};

const RSDP_SIGNATURE: u32 = u32::from_le_bytes(*b"RSD ");
const XSDT_SIGNATURE: u32 = u32::from_le_bytes(*b"XSDT");
const RSDT_SIGNATURE: u32 = u32::from_le_bytes(*b"RSDT");
const DSDT_SIGNATURE: u32 = u32::from_le_bytes(*b"DSDT");
const SSDT_SIGNATURE: u32 = u32::from_le_bytes(*b"SSDT");
const FADT_SIGNATURE: u32 = u32::from_le_bytes(*b"FACP");
const PNP0C50_MARKER: [u8; 4] = [0x50, 0x0C, 0xD0, 0x41];
const ACPI0C50_MARKER: [u8; 4] = [0x50, 0x0C, 0x70, 0x04];
const HID_OVER_I2C: &str = "PNP0C50";
const HIDI2C_DSM_GUID: [u8; 16] = [
    0xF7, 0xF6, 0xDF, 0x3C, 0x67, 0x42, 0x55, 0x45, 0xAD, 0x05, 0xB3, 0x0A, 0x3D, 0x89, 0x38,
    0xDE,
];
const DSM_BODY_BYTES: usize = 48;
const ADDRESS_FIRST: u16 = 0x08;
const ADDRESS_LAST: u16 = 0x77;

static RSDP_HINT: AtomicU64 = AtomicU64::new(0);

pub fn read_table_u8(addr: u64, offset: usize) -> u8 {
    unsafe { read_volatile((addr + offset as u64) as *const u8) }
}

pub fn read_table_u16(addr: u64, offset: usize) -> u16 {
    unsafe { read_volatile((addr + offset as u64) as *const u16) }
}

pub fn read_table_u32(addr: u64, offset: usize) -> u32 {
    unsafe { read_volatile((addr + offset as u64) as *const u32) }
}

pub fn read_table_u64(addr: u64, offset: usize) -> u64 {
    unsafe { read_volatile((addr + offset as u64) as *const u64) }
}

fn valid_table_address(address: u64, length: usize) -> bool {
    if !acpi_table::valid_entry_address(address, length) {
        return false;
    }
    let Some(end) = address.checked_add(length as u64) else {
        return false;
    };
    let limit = memory::physical_limit();
    limit != 0 && end <= limit
}

pub fn set_rsdp(addr: u64) {
    RSDP_HINT.store(addr, Ordering::Relaxed);
}

pub fn rsdp() -> Option<u64> {
    let hint = RSDP_HINT.load(Ordering::Relaxed);
    if hint != 0 && valid_rsdp(hint) {
        return Some(hint);
    }
    find_rsdp()
}

fn find_rsdp() -> Option<u64> {
    let ebda_segment = unsafe { read_volatile(0x40E as *const u16) } as usize;
    let ebda_start = (ebda_segment << 4) as u64;
    let scan = |start: u64, end: u64| -> Option<u64> {
        let mut addr = start;
        while addr + 36 <= end {
            if valid_rsdp(addr) {
                return Some(addr);
            }
            addr += 16;
        }
        None
    };
    scan(ebda_start, ebda_start + 1024).or_else(|| scan(0xE0000, 0x100000))
}

fn valid_rsdp(addr: u64) -> bool {
    if read_table_u32(addr, 0) != RSDP_SIGNATURE {
        return false;
    }
    let revision = read_table_u8(addr, 15);
    let len = if revision >= 2 { 36 } else { 20 };
    let mut sum: u8 = 0;
    for i in 0..len {
        sum = sum.wrapping_add(read_table_u8(addr, i as usize));
    }
    sum == 0
}

pub fn find_table(rsdp: u64, signature: u32) -> Option<u64> {
    if read_table_u8(rsdp, 15) >= 2 {
        let xsdt = read_table_u64(rsdp, 24);
        if valid_table_address(xsdt, acpi_table::HEADER_BYTES) {
            if let Some(table) = find_in_sdt(xsdt, true, signature) {
                return Some(table);
            }
        }
    }
    let rsdt = u64::from(read_table_u32(rsdp, 16));
    if valid_table_address(rsdt, acpi_table::HEADER_BYTES) {
        return find_in_sdt(rsdt, false, signature);
    }
    None
}

pub fn table_length(raw: u32, minimum: usize) -> Option<usize> {
    acpi_table::bounded_length(raw, minimum)
}

fn find_in_sdt(addr: u64, extended: bool, signature: u32) -> Option<u64> {
    if !valid_table_address(addr, acpi_table::HEADER_BYTES) {
        return None;
    }
    let expected = if extended { XSDT_SIGNATURE } else { RSDT_SIGNATURE };
    if read_table_u32(addr, 0) != expected {
        return None;
    }
    let len = acpi_table::bounded_length(read_table_u32(addr, 4), acpi_table::HEADER_BYTES)?;
    if !valid_table_address(addr, len) {
        return None;
    }
    let entry_size = if extended { 8 } else { 4 };
    let mut offset = acpi_table::HEADER_BYTES;
    while offset
        .checked_add(entry_size)
        .is_some_and(|end| end <= len)
    {
        let entry = if extended {
            read_table_u64(addr, offset)
        } else {
            u64::from(read_table_u32(addr, offset))
        };
        if valid_table_address(entry, acpi_table::HEADER_BYTES)
            && read_table_u32(entry, 0) == signature
        {
            return Some(entry);
        }
        offset += entry_size;
    }
    None
}

pub struct DefinitionBlock {
    pub signature: u32,
    pub address: u64,
    pub length: usize,
}

fn fadt_dsdt() -> Option<DefinitionBlock> {
    let rsdp = rsdp()?;
    let fadt = find_table(rsdp, FADT_SIGNATURE)?;
    let length = acpi_table::bounded_length(read_table_u32(fadt, 4), acpi_table::HEADER_BYTES)?;
    if !valid_table_address(fadt, length) {
        return None;
    }
    let header = length.min(acpi_fadt::FADT_EXTENDED_LENGTH);
    let mut bytes = Vec::with_capacity(header);
    for index in 0..header {
        bytes.push(read_table_u8(fadt, index));
    }
    let address = acpi_fadt::dsdt_address(&bytes)?;
    if !valid_table_address(address, acpi_table::HEADER_BYTES) {
        return None;
    }
    let length = acpi_table::bounded_length(
        read_table_u32(address, 4),
        acpi_table::HEADER_BYTES,
    )?;
    if !valid_table_address(address, length) || read_table_u32(address, 0) != DSDT_SIGNATURE {
        return None;
    }
    Some(DefinitionBlock {
        signature: DSDT_SIGNATURE,
        address,
        length,
    })
}

pub fn definition_blocks() -> Vec<DefinitionBlock> {
    let Some(rsdp) = rsdp() else {
        return Vec::new();
    };
    let extended = read_table_u8(rsdp, 15) >= 2 && read_table_u64(rsdp, 24) != 0;
    let root = if extended {
        read_table_u64(rsdp, 24)
    } else {
        u64::from(read_table_u32(rsdp, 16))
    };
    if !valid_table_address(root, acpi_table::HEADER_BYTES)
        || read_table_u32(root, 0)
            != if extended { XSDT_SIGNATURE } else { RSDT_SIGNATURE }
    {
        return Vec::new();
    }
    let mut blocks = Vec::new();
    if let Some(dsdt) = fadt_dsdt() {
        blocks.push(dsdt);
    }
    let Some(total) = acpi_table::bounded_length(read_table_u32(root, 4), acpi_table::HEADER_BYTES)
    else {
        return Vec::new();
    };
    if !valid_table_address(root, total) {
        return Vec::new();
    }
    let entry_size = if extended { 8 } else { 4 };
    let mut offset = acpi_table::HEADER_BYTES;
    while offset
        .checked_add(entry_size)
        .is_some_and(|end| end <= total)
    {
        let entry = if extended {
            read_table_u64(root, offset)
        } else {
            u64::from(read_table_u32(root, offset))
        };
        if valid_table_address(entry, acpi_table::HEADER_BYTES) {
            let signature = read_table_u32(entry, 0);
            if let Some(length) = acpi_table::bounded_length(
                read_table_u32(entry, 4),
                acpi_table::HEADER_BYTES,
            ) {
                if (signature == DSDT_SIGNATURE || signature == SSDT_SIGNATURE)
                    && valid_table_address(entry, length)
                    && !blocks.iter().any(|block| block.address == entry)
                {
                    blocks.push(DefinitionBlock {
                        signature,
                        address: entry,
                        length,
                    });
                }
            }
        }
        offset += entry_size;
    }
    blocks
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn log_hidi2c_dsm(namespace: &aml::Namespace, block: usize, signature: u32, bytes: &[u8]) {
    let mut cursor = 0usize;
    while cursor + HIDI2C_DSM_GUID.len() <= bytes.len() {
        let Some(index) = bytes[cursor..]
            .windows(HIDI2C_DSM_GUID.len())
            .position(|window| window == HIDI2C_DSM_GUID)
        else {
            break;
        };
        let offset = cursor + index;
        if let Some(method) = namespace.method_at(block, offset) {
            let end = method.end.min(bytes.len());
            let start = method.start.min(end);
            let body = &bytes[start..end];
            let shown = &body[..body.len().min(DSM_BODY_BYTES)];
            bootlog::log(&format!(
                "ACPI: HIDI2C _DSM at {} in {} offset {:#x}, body {} B: {:02x?}\n",
                method.path,
                signature_name(signature),
                offset,
                body.len(),
                shown
            ));
        }
        cursor = offset + 1;
    }
}

pub fn s5_types() -> Option<(u64, u64)> {
    let blocks = definition_blocks();
    if blocks.is_empty() {
        return None;
    }
    let mut namespace = aml::Namespace::new();
    for (block_index, block) in blocks.iter().enumerate() {
        let bytes = unsafe {
            core::slice::from_raw_parts(block.address as *const u8, block.length)
        };
        namespace.parse_block(block_index, bytes);
    }
    namespace.sleep_types()
}

pub struct I2cSource {
    pub device: String,
    pub controller: Option<String>,
    pub adr: Option<u32>,
    pub memory: Vec<(u64, u64)>,
    pub addresses: Vec<u8>,
}

impl I2cSource {
    pub fn location(&self) -> Option<(u8, u8)> {
        let adr = self.adr?;
        let device = ((adr >> 16) & 0xFF) as u8;
        let function = adr & 0xFFFF;
        if function > 7 {
            return None;
        }
        Some((device, function as u8))
    }
}

pub struct I2cHidInfo {
    pub sources: Vec<I2cSource>,
    pub addresses: Vec<u8>,
}

impl I2cHidInfo {
    fn empty() -> Self {
        Self {
            sources: Vec::new(),
            addresses: Vec::new(),
        }
    }
}

struct FoundBus {
    block: usize,
    offset: usize,
    signature: u32,
    address: u16,
    speed: u32,
    source: String,
}

impl FoundBus {
    fn usable(&self) -> bool {
        (ADDRESS_FIRST..=ADDRESS_LAST).contains(&self.address)
    }
}

pub fn log_i2c_hid_devices() -> I2cHidInfo {
    let blocks = definition_blocks();
    if blocks.is_empty() {
        return I2cHidInfo::empty();
    }
    let mut total_bytes = 0usize;
    let mut ssdt_count = 0usize;
    let mut pnp0c50 = 0usize;
    let mut acpi0c50 = 0usize;
    let mut addresses: Vec<u8> = Vec::new();
    let mut buses: Vec<FoundBus> = Vec::new();
    let mut namespace = aml::Namespace::new();
    for (block_index, block) in blocks.iter().enumerate() {
        total_bytes += block.length;
        if block.signature == SSDT_SIGNATURE {
            ssdt_count += 1;
        }
        let bytes = unsafe {
            core::slice::from_raw_parts(block.address as *const u8, block.length)
        };
        namespace.parse_block(block_index, bytes);
        log_hidi2c_dsm(&namespace, block_index, block.signature, bytes);
        if contains(bytes, &PNP0C50_MARKER) || contains(bytes, b"PNP0C50") {
            pnp0c50 += 1;
        }
        if contains(bytes, &ACPI0C50_MARKER) || contains(bytes, b"ACPI0C50") {
            acpi0c50 += 1;
        }
        for index in 0..bytes.len() {
            let Some(bus) = acpi_i2c::parse(bytes, index) else {
                continue;
            };
            let found = FoundBus {
                block: block_index,
                offset: index,
                signature: block.signature,
                address: bus.address,
                speed: bus.speed,
                source: String::from(bus.source),
            };
            if found.usable() && !addresses.contains(&(bus.address as u8)) {
                addresses.push(bus.address as u8);
            }
            buses.push(found);
        }
    }
    bootlog::log(&format!(
        "ACPI: definition blocks {}, DSDT/SSDT {} B, SSDTs {}\n",
        blocks.len(),
        total_bytes,
        ssdt_count
    ));
    bootlog::log(&format!(
        "ACPI: HID over I2C markers PNP0C50 {}, ACPI0C50 {}, I2C serial bus {}, usable addresses {}\n",
        pnp0c50,
        acpi0c50,
        buses.len(),
        addresses.len()
    ));
    for bus in &buses {
        let owner = namespace.device_at(bus.block, bus.offset);
        bootlog::log(&format!(
            "ACPI: I2C serial bus in {} at {:#x}: address {:#04x}, speed {}, source \"{}\", device {}{}\n",
            signature_name(bus.signature),
            bus.offset,
            bus.address,
            bus.speed,
            bus.source,
            match owner {
                Some(span) => format!("\"{}\"", span.path),
                None => String::from("unknown"),
            },
            if bus.usable() {
                ""
            } else {
                " (not usable as 7-bit master address)"
            }
        ));
    }
    let mut info = I2cHidInfo::empty();
    let mut controllers: Vec<String> = Vec::new();
    for node in namespace.nodes() {
        if !node.has_id(HID_OVER_I2C) {
            continue;
        }
        let controller = namespace.nearest_with_adr(&node.path);
        let memory = controller
            .and_then(|item| item.crs.as_deref())
            .map(aml::memory_ranges)
            .unwrap_or_default();
        let mut owned: Vec<u8> = Vec::new();
        let mut owned_count = 0usize;
        for bus in &buses {
            let Some(span) = namespace.device_at(bus.block, bus.offset) else {
                continue;
            };
            if !aml::path_eq(&span.path, &node.path) {
                continue;
            }
            if let Some(item) = controller {
                if !aml::path_eq(&bus.source, &item.path) {
                    continue;
                }
            }
            owned_count += 1;
            let value = bus.address as u8;
            if bus.usable() && !owned.contains(&value) {
                owned.push(value);
            }
        }
        if owned.is_empty() {
            if let Some(value) = node.crs.as_deref().and_then(serial_address) {
                owned.push(value);
            }
        }
        if let Some(item) = controller {
            if !controllers.iter().any(|path| path == &item.path) {
                controllers.push(item.path.clone());
                bootlog::log(&format!(
                    "ACPI: I2C controller \"{}\" HID {}, {}, memory {} range(s)\n",
                    item.path,
                    log_id(item.hid.as_deref()),
                    log_adr(item.adr),
                    memory.len()
                ));
            }
        }
        bootlog::log(&format!(
            "ACPI: I2C HID \"{}\" HID {}, CID {}, {}, controller {}, {} descriptor(s){}\n",
            node.path,
            log_id(node.hid.as_deref()),
            node.cid.len(),
            log_addresses(&owned, node.crs_method),
            match controller {
                Some(item) => format!("\"{}\"", item.path),
                None => String::from("unknown"),
            },
            owned_count,
            if node.crs_method { ", _CRS method" } else { "" }
        ));
        info.sources.push(I2cSource {
            device: node.path.clone(),
            controller: controller.map(|item| item.path.clone()),
            adr: controller.and_then(|item| item.adr).map(|value| value as u32),
            memory,
            addresses: owned,
        });
    }
    if info.sources.is_empty() {
        bootlog::log(&format!(
            "ACPI: namespace nodes {}, no HID over I2C source\n",
            namespace.nodes().len()
        ));
    } else {
        bootlog::log(&format!(
            "ACPI: namespace nodes {}, HID over I2C sources {}, addresses {}\n",
            namespace.nodes().len(),
            info.sources.len(),
            addresses.len()
        ));
    }
    info.addresses = addresses;
    info
}

fn serial_address(resources: &[u8]) -> Option<u8> {
    for index in 0..resources.len() {
        let Some(bus) = acpi_i2c::parse(resources, index) else {
            continue;
        };
        if (ADDRESS_FIRST..=ADDRESS_LAST).contains(&bus.address) {
            return Some(bus.address as u8);
        }
    }
    None
}

fn log_id(id: Option<&str>) -> String {
    match id {
        Some(value) => format!("\"{}\"", value),
        None => String::from("none"),
    }
}

fn log_adr(adr: Option<u64>) -> String {
    match adr {
        Some(value) => {
            let value = value as u32;
            let device = (value >> 16) & 0xFF;
            let function = value & 0xFFFF;
            if function <= 7 {
                format!("_ADR {:#010x} -> {:02X}.{}", value, device, function)
            } else {
                format!("_ADR {:#010x}", value)
            }
        }
        None => String::from("_ADR none"),
    }
}

fn log_addresses(addresses: &[u8], method: bool) -> String {
    if addresses.is_empty() {
        if method {
            return String::from("address unknown (_CRS is a method)");
        }
        return String::from("address unknown");
    }
    if addresses.len() == 1 {
        return format!("address {:#04x}", addresses[0]);
    }
    let mut text = String::from("addresses ");
    for (index, address) in addresses.iter().enumerate() {
        if index > 0 {
            text.push_str(", ");
        }
        text.push_str(&format!("{:#04x}", address));
    }
    text
}

fn signature_name(signature: u32) -> &'static str {
    if signature == DSDT_SIGNATURE {
        "DSDT"
    } else if signature == SSDT_SIGNATURE {
        "SSDT"
    } else {
        "ACPI"
    }
}
