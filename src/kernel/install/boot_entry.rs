use alloc::vec::Vec;
use uefi::table::runtime::{RuntimeServices, VariableAttributes, VariableVendor};
use uefi::CStr16;
use crate::kernel::fs::PartitionInfo;

pub const DESCRIPTION: &str = "Mind OS";
pub const ENTRY_PATH: &str = "\\EFI\\MindOS\\BOOTX64.EFI";

const ENTRY_SCAN_LIMIT: u16 = 0x00FF;
const LOAD_OPTION_ACTIVE: u32 = 1;
const MEDIA_HARD_DRIVE: u8 = 0x01;
const MEDIA_FILE_PATH: u8 = 0x04;
const END_ENTIRE: u8 = 0xFF;

fn attributes() -> VariableAttributes {
    VariableAttributes::NON_VOLATILE
        | VariableAttributes::BOOTSERVICE_ACCESS
        | VariableAttributes::RUNTIME_ACCESS
}

fn variable_name(index: u16) -> [u16; 9] {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut name = [0u16; 9];
    for (slot, unit) in "Boot".encode_utf16().enumerate() {
        name[slot] = unit;
    }
    for digit in 0..4 {
        let shift = 12 - digit * 4;
        let value = ((index >> shift) & 0xF) as usize;
        name[4 + digit] = HEX[value] as u16;
    }
    name
}

fn read(runtime: &RuntimeServices, name: &CStr16) -> Option<Vec<u8>> {
    let size = runtime
        .get_variable_size(name, &VariableVendor::GLOBAL_VARIABLE)
        .ok()?;
    if size == 0 {
        return None;
    }
    let mut buffer = Vec::new();
    buffer.resize(size, 0);
    let (data, _) = runtime
        .get_variable(name, &VariableVendor::GLOBAL_VARIABLE, &mut buffer)
        .ok()?;
    Some(data.to_vec())
}

fn description_span(data: &[u8]) -> Option<(usize, usize)> {
    if data.len() < 8 {
        return None;
    }
    let start = 6usize;
    let mut end = start;
    while end + 2 <= data.len() {
        if data[end] == 0 && data[end + 1] == 0 {
            return Some((start, end));
        }
        end += 2;
    }
    None
}

fn is_mind_os(data: &[u8]) -> bool {
    let Some((start, end)) = description_span(data) else {
        return false;
    };
    let text = &data[start..end];
    let expected: Vec<u16> = DESCRIPTION.encode_utf16().collect();
    if text.len() != expected.len() * 2 {
        return false;
    }
    for (index, unit) in expected.iter().enumerate() {
        let raw = u16::from_le_bytes([text[index * 2], text[index * 2 + 1]]);
        if raw != *unit {
            return false;
        }
    }
    true
}

fn matches_partition(data: &[u8], part: &PartitionInfo) -> bool {
    let Some((_, end)) = description_span(data) else {
        return false;
    };
    let path = &data[end + 2..];
    let mut offset = 0usize;
    while offset + 4 <= path.len() {
        let kind = path[offset];
        let sub_type = path[offset + 1];
        let length = u16::from_le_bytes([path[offset + 2], path[offset + 3]]) as usize;
        if length < 4 || offset + length > path.len() {
            return false;
        }
        if kind == 0x7F {
            break;
        }
        if kind == 0x04 && sub_type == MEDIA_HARD_DRIVE && length >= 42 {
            let number = u32::from_le_bytes(path[offset + 4..offset + 8].try_into().unwrap());
            let start = u64::from_le_bytes(path[offset + 8..offset + 16].try_into().unwrap());
            let size = u64::from_le_bytes(path[offset + 16..offset + 24].try_into().unwrap());
            let mut signature = [0u8; 16];
            signature.copy_from_slice(&path[offset + 24..offset + 40]);
            return number == part.number
                && start == part.start_lba as u64
                && size == part.sectors as u64
                && signature == part.signature;
        }
        offset += length;
    }
    false
}

fn find_slot(runtime: &RuntimeServices, part: &PartitionInfo) -> Option<u16> {
    let mut free = None;
    for index in 0..=ENTRY_SCAN_LIMIT {
        let name = variable_name(index);
        let name = CStr16::from_u16_with_nul(&name).ok()?;
        match read(runtime, name) {
            Some(data) => {
                if is_mind_os(&data) && matches_partition(&data, part) {
                    return Some(index);
                }
            }
            None => {
                if free.is_none() {
                    free = Some(index);
                }
            }
        }
    }
    free
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn device_path(part: &PartitionInfo) -> Vec<u8> {
    let mut out = Vec::with_capacity(96);
    out.push(0x04);
    out.push(MEDIA_HARD_DRIVE);
    push_u16(&mut out, 42);
    out.extend_from_slice(&part.number.to_le_bytes());
    out.extend_from_slice(&(part.start_lba as u64).to_le_bytes());
    out.extend_from_slice(&(part.sectors as u64).to_le_bytes());
    out.extend_from_slice(&part.signature);
    let format = if part.is_gpt { 0x02 } else { 0x01 };
    out.push(format);
    out.push(format);
    let units: Vec<u16> = ENTRY_PATH.encode_utf16().chain(core::iter::once(0)).collect();
    out.push(0x04);
    out.push(MEDIA_FILE_PATH);
    push_u16(&mut out, (4 + units.len() * 2) as u16);
    for unit in units {
        push_u16(&mut out, unit);
    }
    out.extend_from_slice(&[0x7F, END_ENTIRE, 0x04, 0x00]);
    out
}

fn option_data(part: &PartitionInfo) -> Vec<u8> {
    let path = device_path(part);
    let mut data = Vec::with_capacity(path.len() + 32);
    data.extend_from_slice(&LOAD_OPTION_ACTIVE.to_le_bytes());
    push_u16(&mut data, path.len() as u16);
    for unit in DESCRIPTION.encode_utf16() {
        push_u16(&mut data, unit);
    }
    push_u16(&mut data, 0);
    data.extend_from_slice(&path);
    data
}

fn read_order(runtime: &RuntimeServices) -> Vec<u16> {
    let raw = boot_order_name();
    let Ok(name) = CStr16::from_u16_with_nul(&raw) else {
        return Vec::new();
    };
    let Some(data) = read(runtime, name) else {
        return Vec::new();
    };
    data.chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect()
}

fn boot_order_name() -> [u16; 10] {
    let mut name = [0u16; 10];
    for (slot, unit) in "BootOrder".encode_utf16().enumerate() {
        name[slot] = unit;
    }
    name
}

fn write_order(runtime: &RuntimeServices, index: u16, add: bool) -> bool {
    let mut order = read_order(runtime);
    order.retain(|value| *value != index);
    if add {
        order.insert(0, index);
    }
    let raw = boot_order_name();
    let Ok(name) = CStr16::from_u16_with_nul(&raw) else {
        return false;
    };
    if order.is_empty() {
        return runtime
            .delete_variable(name, &VariableVendor::GLOBAL_VARIABLE)
            .is_ok();
    }
    let mut data = Vec::with_capacity(order.len() * 2);
    for value in order {
        data.extend_from_slice(&value.to_le_bytes());
    }
    runtime
        .set_variable(
            name,
            &VariableVendor::GLOBAL_VARIABLE,
            attributes(),
            &data,
        )
        .is_ok()
}

pub fn write(runtime: &RuntimeServices, part: &PartitionInfo) -> Option<u16> {
    let index = find_slot(runtime, part)?;
    let name = variable_name(index);
    let name = CStr16::from_u16_with_nul(&name).ok()?;
    let data = option_data(part);
    runtime
        .set_variable(
            name,
            &VariableVendor::GLOBAL_VARIABLE,
            attributes(),
            &data,
        )
        .ok()?;
    if !write_order(runtime, index, true) {
        return None;
    }
    Some(index)
}

pub fn remove(runtime: &RuntimeServices, part: &PartitionInfo) -> usize {
    let mut removed = 0;
    for index in 0..=ENTRY_SCAN_LIMIT {
        let name = variable_name(index);
        let Ok(name) = CStr16::from_u16_with_nul(&name) else {
            continue;
        };
        let Some(data) = read(runtime, name) else {
            continue;
        };
        if is_mind_os(&data) && matches_partition(&data, part) {
            if runtime
                .delete_variable(name, &VariableVendor::GLOBAL_VARIABLE)
                .is_ok()
            {
                write_order(runtime, index, false);
                removed += 1;
            }
        }
    }
    removed
}
