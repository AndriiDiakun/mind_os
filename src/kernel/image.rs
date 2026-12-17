#[cfg(not(test))]
use alloc::vec::Vec;
#[cfg(test)]
use std::vec::Vec;

const DOS_SIGNATURE_OFFSET: usize = 0x3C;
const NT_SIGNATURE: u32 = 0x0000_4550;
const SECTION_TABLE_START: usize = 24;
const SECTION_HEADER_SIZE: usize = 40;
const SECTION_VIRTUAL_SIZE: usize = 8;
const SECTION_VIRTUAL_ADDRESS: usize = 12;
const SECTION_RAW_SIZE: usize = 16;
const SECTION_CHARACTERISTICS: usize = 36;
const MEM_EXECUTE: u32 = 0x2000_0000;
const MEM_READ: u32 = 0x4000_0000;
const MEM_WRITE: u32 = 0x8000_0000;

pub struct ImageSection {
    pub offset: u64,
    pub len: u64,
    pub writable: bool,
    pub executable: bool,
}

pub fn sections(image: &[u8]) -> Result<Vec<ImageSection>, &'static str> {
    if image.len() < DOS_SIGNATURE_OFFSET + 4 {
        return Err("kernel image is too small");
    }
    let nt = read_u32(image, DOS_SIGNATURE_OFFSET)? as usize;
    if read_u32(image, nt)? != NT_SIGNATURE {
        return Err("kernel image is not PE/COFF");
    }
    let count = read_u16(image, nt + 6)? as usize;
    let optional = read_u16(image, nt + 20)? as usize;
    let table = nt
        .checked_add(SECTION_TABLE_START)
        .and_then(|value| value.checked_add(optional))
        .ok_or("kernel image section table overflow")?;

    let mut sections = Vec::new();
    for index in 0..count {
        let header = table
            .checked_add(index.checked_mul(SECTION_HEADER_SIZE).ok_or("kernel image section overflow")?)
            .ok_or("kernel image section header overflow")?;
        let virtual_size = read_u32(image, header + SECTION_VIRTUAL_SIZE)? as u64;
        let virtual_address = read_u32(image, header + SECTION_VIRTUAL_ADDRESS)? as u64;
        let raw_size = read_u32(image, header + SECTION_RAW_SIZE)? as u64;
        let characteristics = read_u32(image, header + SECTION_CHARACTERISTICS)?;
        let len = virtual_size.max(raw_size);
        if len == 0 || characteristics & MEM_WRITE != 0 {
            continue;
        }
        let executable = characteristics & MEM_EXECUTE != 0;
        let readable = characteristics & MEM_READ != 0;
        if !executable && !readable {
            continue;
        }
        sections.push(ImageSection {
            offset: virtual_address,
            len,
            writable: false,
            executable,
        });
    }
    if sections.is_empty() {
        return Err("kernel image has no mappable sections");
    }
    Ok(sections)
}

fn read_u16(image: &[u8], offset: usize) -> Result<u16, &'static str> {
    let bytes = read_bytes(image, offset, 2)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(image: &[u8], offset: usize) -> Result<u32, &'static str> {
    let bytes = read_bytes(image, offset, 4)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_bytes(image: &[u8], offset: usize, width: usize) -> Result<&[u8], &'static str> {
    let end = offset.checked_add(width).ok_or("kernel image header overflow")?;
    image
        .get(offset..end)
        .ok_or("kernel image header is out of bounds")
}

#[cfg(test)]
mod tests {
    use super::{sections, MEM_EXECUTE, MEM_READ, MEM_WRITE};
    use std::vec;

    const NT: usize = 0x40;
    const OPTIONAL: usize = 0xF0;
    const TABLE: usize = NT + 24 + OPTIONAL;

    fn image() -> vec::Vec<u8> {
        let mut bytes = vec![0u8; TABLE + 3 * 40];
        bytes[0x3C..0x40].copy_from_slice(&(NT as u32).to_le_bytes());
        bytes[NT..NT + 4].copy_from_slice(&0x0000_4550u32.to_le_bytes());
        bytes[NT + 6..NT + 8].copy_from_slice(&3u16.to_le_bytes());
        bytes[NT + 20..NT + 22].copy_from_slice(&(OPTIONAL as u16).to_le_bytes());
        write_section(&mut bytes, 0, 0x1000, 0x1000, MEM_EXECUTE | MEM_READ);
        write_section(&mut bytes, 1, 0x2000, 0x800, MEM_READ);
        write_section(&mut bytes, 2, 0x3000, 0x400, MEM_READ | MEM_WRITE);
        bytes
    }

    fn write_section(bytes: &mut [u8], index: usize, address: u32, size: u32, flags: u32) {
        let header = TABLE + index * 40;
        bytes[header + 8..header + 12].copy_from_slice(&size.to_le_bytes());
        bytes[header + 12..header + 16].copy_from_slice(&address.to_le_bytes());
        bytes[header + 16..header + 20].copy_from_slice(&size.to_le_bytes());
        bytes[header + 36..header + 40].copy_from_slice(&flags.to_le_bytes());
    }

    #[test]
    fn executable_and_read_only_sections_are_selected() {
        let parsed = sections(&image()).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].offset, 0x1000);
        assert_eq!(parsed[0].len, 0x1000);
        assert!(parsed[0].executable);
        assert!(!parsed[0].writable);
        assert_eq!(parsed[1].offset, 0x2000);
        assert!(!parsed[1].executable);
        assert!(!parsed[1].writable);
    }

    #[test]
    fn writable_sections_are_skipped() {
        let parsed = sections(&image()).unwrap();
        assert!(parsed.iter().all(|section| section.offset != 0x3000));
    }

    #[test]
    fn malformed_images_are_rejected() {
        assert!(sections(&[]).is_err());
        let mut bytes = image();
        bytes[NT..NT + 4].copy_from_slice(b"NOPE");
        assert!(sections(&bytes).is_err());
        let mut bytes = image();
        bytes[0x3C..0x40].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
        assert!(sections(&bytes).is_err());
    }
}
