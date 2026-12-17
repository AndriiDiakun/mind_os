#[cfg(not(test))]
use alloc::vec::Vec;

pub const EHDR_SIZE: u64 = 64;
pub const PHDR_SIZE: u64 = 56;
pub const MAX_PROGRAM_HEADERS: u16 = 64;

pub const PT_LOAD: u32 = 1;
pub const PT_DYNAMIC: u32 = 2;

pub const PF_X: u32 = 1;
pub const PF_W: u32 = 2;

pub const ET_EXEC: u16 = 2;
pub const ET_DYN: u16 = 3;
pub const EM_X86_64: u16 = 62;

pub const DT_NULL: i64 = 0;
pub const DT_RELA: i64 = 7;
pub const DT_RELASZ: i64 = 8;
pub const DT_RELAENT: i64 = 9;

pub const R_X86_64_NONE: u32 = 0;
pub const R_X86_64_RELATIVE: u32 = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ElfError {
    TooSmall,
    BadMagic,
    NotElf64,
    NotLittleEndian,
    BadVersion,
    UnsupportedType,
    UnsupportedMachine,
    BadHeaderSize,
    BadProgramHeaderSize,
    NoProgramHeaders,
    TooManyProgramHeaders,
    ProgramHeaderOutOfRange,
    SegmentOutOfRange,
    SegmentLargerThanFile,
    SegmentOverflow,
    SegmentMisaligned,
    WritableExecutable,
    BadAlignment,
    BadDynamic,
}

impl ElfError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TooSmall => "file is smaller than the ELF64 header",
            Self::BadMagic => "missing ELF magic",
            Self::NotElf64 => "not a 64-bit ELF",
            Self::NotLittleEndian => "not a little-endian ELF",
            Self::BadVersion => "unsupported ELF version",
            Self::UnsupportedType => "unsupported ELF type",
            Self::UnsupportedMachine => "unsupported ELF machine",
            Self::BadHeaderSize => "unexpected ELF header size",
            Self::BadProgramHeaderSize => "unexpected program header size",
            Self::NoProgramHeaders => "no program headers",
            Self::TooManyProgramHeaders => "too many program headers",
            Self::ProgramHeaderOutOfRange => "program header table out of range",
            Self::SegmentOutOfRange => "segment out of file range",
            Self::SegmentLargerThanFile => "segment file size exceeds memory size",
            Self::SegmentOverflow => "segment address overflow",
            Self::SegmentMisaligned => "segment offset and address are not page-congruent",
            Self::WritableExecutable => "segment is both writable and executable",
            Self::BadAlignment => "segment alignment is not a power of two",
            Self::BadDynamic => "dynamic segment is malformed",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ProgramHeader {
    pub kind: u32,
    pub flags: u32,
    pub offset: u64,
    pub vaddr: u64,
    pub filesz: u64,
    pub memsz: u64,
    pub align: u64,
}

#[derive(Debug)]
pub struct ElfImage<'a> {
    bytes: &'a [u8],
    kind: u16,
    entry: u64,
    headers: Vec<ProgramHeader>,
}

impl<'a> ElfImage<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, ElfError> {
        if bytes.len() < EHDR_SIZE as usize {
            return Err(ElfError::TooSmall);
        }
        if &bytes[0..4] != b"\x7fELF" {
            return Err(ElfError::BadMagic);
        }
        if bytes[4] != 2 {
            return Err(ElfError::NotElf64);
        }
        if bytes[5] != 1 {
            return Err(ElfError::NotLittleEndian);
        }
        if bytes[6] != 1 {
            return Err(ElfError::BadVersion);
        }

        let kind = read_u16(bytes, 16).ok_or(ElfError::TooSmall)?;
        if kind != ET_EXEC && kind != ET_DYN {
            return Err(ElfError::UnsupportedType);
        }
        let machine = read_u16(bytes, 18).ok_or(ElfError::TooSmall)?;
        if machine != EM_X86_64 {
            return Err(ElfError::UnsupportedMachine);
        }
        let entry = read_u64(bytes, 24).ok_or(ElfError::TooSmall)?;
        let phoff = read_u64(bytes, 32).ok_or(ElfError::TooSmall)?;
        let ehsize = read_u16(bytes, 52).ok_or(ElfError::TooSmall)?;
        if ehsize as u64 != EHDR_SIZE {
            return Err(ElfError::BadHeaderSize);
        }
        let phentsize = read_u16(bytes, 54).ok_or(ElfError::TooSmall)?;
        if phentsize as u64 != PHDR_SIZE {
            return Err(ElfError::BadProgramHeaderSize);
        }
        let phnum = read_u16(bytes, 56).ok_or(ElfError::TooSmall)?;
        if phnum == 0 {
            return Err(ElfError::NoProgramHeaders);
        }
        if phnum > MAX_PROGRAM_HEADERS {
            return Err(ElfError::TooManyProgramHeaders);
        }

        let table_size = (phnum as u64)
            .checked_mul(PHDR_SIZE)
            .ok_or(ElfError::ProgramHeaderOutOfRange)?;
        let table_end = phoff
            .checked_add(table_size)
            .ok_or(ElfError::ProgramHeaderOutOfRange)?;
        if table_end > bytes.len() as u64 {
            return Err(ElfError::ProgramHeaderOutOfRange);
        }

        let mut headers = Vec::with_capacity(phnum as usize);
        let mut load_count = 0usize;
        let mut dynamic_count = 0usize;
        for index in 0..phnum as u64 {
            let base = phoff + index * PHDR_SIZE;
            let header = ProgramHeader {
                kind: read_u32(bytes, base).ok_or(ElfError::ProgramHeaderOutOfRange)?,
                flags: read_u32(bytes, base + 4).ok_or(ElfError::ProgramHeaderOutOfRange)?,
                offset: read_u64(bytes, base + 8).ok_or(ElfError::ProgramHeaderOutOfRange)?,
                vaddr: read_u64(bytes, base + 16).ok_or(ElfError::ProgramHeaderOutOfRange)?,
                filesz: read_u64(bytes, base + 32).ok_or(ElfError::ProgramHeaderOutOfRange)?,
                memsz: read_u64(bytes, base + 40).ok_or(ElfError::ProgramHeaderOutOfRange)?,
                align: read_u64(bytes, base + 48).ok_or(ElfError::ProgramHeaderOutOfRange)?,
            };
            validate_header(bytes, &header)?;
            match header.kind {
                PT_LOAD => load_count += 1,
                PT_DYNAMIC => dynamic_count += 1,
                _ => {}
            }
            headers.push(header);
        }

        if load_count == 0 {
            return Err(ElfError::NoProgramHeaders);
        }
        if dynamic_count > 1 {
            return Err(ElfError::BadDynamic);
        }

        Ok(Self {
            bytes,
            kind,
            entry,
            headers,
        })
    }

    pub const fn entry(&self) -> u64 {
        self.entry
    }

    pub const fn is_pie(&self) -> bool {
        self.kind == ET_DYN
    }

    pub fn program_headers(&self) -> &[ProgramHeader] {
        &self.headers
    }

    pub fn segment_bytes(&self, header: &ProgramHeader) -> &'a [u8] {
        let start = header.offset as usize;
        let end = start + header.filesz as usize;
        &self.bytes[start..end]
    }
}

fn validate_header(bytes: &[u8], header: &ProgramHeader) -> Result<(), ElfError> {
    let file_end = header
        .offset
        .checked_add(header.filesz)
        .ok_or(ElfError::SegmentOutOfRange)?;
    if file_end > bytes.len() as u64 {
        return Err(ElfError::SegmentOutOfRange);
    }

    if header.kind == PT_DYNAMIC {
        if header.filesz % 16 != 0 {
            return Err(ElfError::BadDynamic);
        }
        header
            .vaddr
            .checked_add(header.filesz)
            .ok_or(ElfError::SegmentOverflow)?;
        return Ok(());
    }

    if header.kind != PT_LOAD {
        return Ok(());
    }

    if header.filesz > header.memsz {
        return Err(ElfError::SegmentLargerThanFile);
    }
    header
        .vaddr
        .checked_add(header.memsz)
        .ok_or(ElfError::SegmentOverflow)?;

    if header.flags & PF_W != 0 && header.flags & PF_X != 0 {
        return Err(ElfError::WritableExecutable);
    }

    if header.align > 1 {
        if !header.align.is_power_of_two() {
            return Err(ElfError::BadAlignment);
        }
        if header.vaddr % header.align != header.offset % header.align {
            return Err(ElfError::SegmentMisaligned);
        }
    }

    Ok(())
}

fn read_u16(bytes: &[u8], offset: u64) -> Option<u16> {
    let slice = slice_at(bytes, offset, 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: u64) -> Option<u32> {
    let slice = slice_at(bytes, offset, 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64(bytes: &[u8], offset: u64) -> Option<u64> {
    let slice = slice_at(bytes, offset, 8)?;
    let mut raw = [0u8; 8];
    raw.copy_from_slice(slice);
    Some(u64::from_le_bytes(raw))
}

fn slice_at(bytes: &[u8], offset: u64, len: usize) -> Option<&[u8]> {
    let start = usize::try_from(offset).ok()?;
    let end = start.checked_add(len)?;
    bytes.get(start..end)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EHDR: usize = EHDR_SIZE as usize;
    const PHDR: usize = PHDR_SIZE as usize;
    const PF_R: u32 = 4;

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn put_header(
        bytes: &mut [u8],
        index: usize,
        kind: u32,
        flags: u32,
        offset: u64,
        vaddr: u64,
        filesz: u64,
        memsz: u64,
        align: u64,
    ) {
        let base = EHDR + index * PHDR;
        put_u32(bytes, base, kind);
        put_u32(bytes, base + 4, flags);
        put_u64(bytes, base + 8, offset);
        put_u64(bytes, base + 16, vaddr);
        put_u64(bytes, base + 24, vaddr);
        put_u64(bytes, base + 32, filesz);
        put_u64(bytes, base + 40, memsz);
        put_u64(bytes, base + 48, align);
    }

    fn image() -> Vec<u8> {
        let mut bytes = vec![0u8; 0x400];
        bytes[0..4].copy_from_slice(b"\x7fELF");
        bytes[4] = 2;
        bytes[5] = 1;
        bytes[6] = 1;
        put_u16(&mut bytes, 16, ET_DYN);
        put_u16(&mut bytes, 18, EM_X86_64);
        put_u32(&mut bytes, 20, 1);
        put_u64(&mut bytes, 24, 0x100);
        put_u64(&mut bytes, 32, EHDR as u64);
        put_u16(&mut bytes, 52, EHDR as u16);
        put_u16(&mut bytes, 54, PHDR as u16);
        put_u16(&mut bytes, 56, 2);
        put_header(&mut bytes, 0, PT_LOAD, PF_R | PF_X, 0, 0, 0x200, 0x200, 0x1000);
        put_header(&mut bytes, 1, PT_LOAD, PF_R | PF_W, 0x200, 0x200, 8, 16, 0x1000);
        bytes
    }

    #[test]
    fn parses_a_valid_pie_image() {
        let bytes = image();
        let elf = ElfImage::parse(&bytes).unwrap();
        assert!(elf.is_pie());
        assert_eq!(elf.entry(), 0x100);
        assert_eq!(elf.program_headers().len(), 2);
        assert_eq!(elf.program_headers()[0].kind, PT_LOAD);
        assert_eq!(elf.program_headers()[1].memsz, 16);
        assert_eq!(elf.segment_bytes(&elf.program_headers()[1]).len(), 8);
    }

    #[test]
    fn rejects_bad_magic() {
        let mut bytes = image();
        bytes[0] = 0;
        assert_eq!(ElfImage::parse(&bytes).unwrap_err(), ElfError::BadMagic);
    }

    #[test]
    fn rejects_truncated_header() {
        let bytes = vec![0u8; 16];
        assert_eq!(ElfImage::parse(&bytes).unwrap_err(), ElfError::TooSmall);
    }

    #[test]
    fn rejects_unsupported_machine() {
        let mut bytes = image();
        put_u16(&mut bytes, 18, 3);
        assert_eq!(
            ElfImage::parse(&bytes).unwrap_err(),
            ElfError::UnsupportedMachine
        );
    }

    #[test]
    fn rejects_filesz_larger_than_memsz() {
        let mut bytes = image();
        put_header(&mut bytes, 1, PT_LOAD, PF_R, 0x200, 0x200, 32, 16, 0x1000);
        assert_eq!(
            ElfImage::parse(&bytes).unwrap_err(),
            ElfError::SegmentLargerThanFile
        );
    }

    #[test]
    fn rejects_segment_outside_file() {
        let mut bytes = image();
        put_header(&mut bytes, 1, PT_LOAD, PF_R, 0x300, 0x300, 0x200, 0x200, 0x1000);
        assert_eq!(
            ElfImage::parse(&bytes).unwrap_err(),
            ElfError::SegmentOutOfRange
        );
    }

    #[test]
    fn rejects_writable_executable_segment() {
        let mut bytes = image();
        put_header(&mut bytes, 0, PT_LOAD, PF_R | PF_W | PF_X, 0, 0, 0x200, 0x200, 0x1000);
        assert_eq!(
            ElfImage::parse(&bytes).unwrap_err(),
            ElfError::WritableExecutable
        );
    }

    #[test]
    fn rejects_incongruent_segment() {
        let mut bytes = image();
        put_header(&mut bytes, 1, PT_LOAD, PF_R, 0x200, 0x300, 8, 16, 0x1000);
        assert_eq!(
            ElfImage::parse(&bytes).unwrap_err(),
            ElfError::SegmentMisaligned
        );
    }

    #[test]
    fn rejects_bad_alignment() {
        let mut bytes = image();
        put_header(&mut bytes, 1, PT_LOAD, PF_R, 0x200, 0x200, 8, 16, 0x3000);
        assert_eq!(ElfImage::parse(&bytes).unwrap_err(), ElfError::BadAlignment);
    }

    #[test]
    fn rejects_header_table_outside_file() {
        let mut bytes = image();
        put_u64(&mut bytes, 32, 0x3F0);
        assert_eq!(
            ElfImage::parse(&bytes).unwrap_err(),
            ElfError::ProgramHeaderOutOfRange
        );
    }

    #[test]
    fn rejects_zero_program_headers() {
        let mut bytes = image();
        put_u16(&mut bytes, 56, 0);
        assert_eq!(
            ElfImage::parse(&bytes).unwrap_err(),
            ElfError::NoProgramHeaders
        );
    }

    #[test]
    fn rejects_several_dynamic_segments() {
        let mut bytes = image();
        put_u16(&mut bytes, 56, 3);
        put_header(&mut bytes, 1, PT_DYNAMIC, PF_R, 0x200, 0x200, 16, 16, 1);
        put_header(&mut bytes, 2, PT_DYNAMIC, PF_R, 0x220, 0x220, 16, 16, 1);
        assert_eq!(ElfImage::parse(&bytes).unwrap_err(), ElfError::BadDynamic);
    }

    #[test]
    fn accepts_a_zero_length_load_segment() {
        let mut bytes = image();
        put_header(&mut bytes, 1, PT_LOAD, PF_R, 0x200, 0x200, 0, 0, 0x1000);
        let elf = ElfImage::parse(&bytes).unwrap();
        assert_eq!(elf.program_headers()[1].memsz, 0);
    }

    #[test]
    fn rejects_a_segment_file_range_that_overflows() {
        let mut bytes = image();
        put_header(
            &mut bytes,
            1,
            PT_LOAD,
            PF_R,
            u64::MAX - 4,
            0x200,
            8,
            8,
            1,
        );
        assert_eq!(
            ElfImage::parse(&bytes).unwrap_err(),
            ElfError::SegmentOutOfRange
        );
    }

    #[test]
    fn rejects_a_segment_address_range_that_overflows() {
        let mut bytes = image();
        put_header(
            &mut bytes,
            1,
            PT_LOAD,
            PF_R,
            0x200,
            u64::MAX - 4,
            8,
            8,
            1,
        );
        assert_eq!(
            ElfImage::parse(&bytes).unwrap_err(),
            ElfError::SegmentOverflow
        );
    }
}
