#[cfg(not(test))]
use alloc::vec::Vec;

use super::config;
use super::elf::{self, ElfImage, ProgramHeader};
use super::layout;
use crate::kernel::memory::paging;
use crate::kernel::memory::paging::layout::{align_down, align_up, PAGE_SIZE};
use crate::kernel::memory::FRAME_ALLOCATOR;
use crate::kernel::utils::timer;

pub const RELOCATION_LIMIT: u64 = 4096;

const RELA_ENTRY: u64 = 24;
const DYNAMIC_ENTRY: u64 = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LoadError {
    Elf(elf::ElfError),
    OutsideWindow,
    EntryOutOfRange,
    OutOfMemory,
    MapFailed,
    PageMissing,
    WritableExecutable,
    BadRelocationTable,
    TooManyRelocations,
    RelocationOutOfRange,
    UnsupportedRelocation,
    TooManyPages,
}

impl LoadError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Elf(error) => error.as_str(),
            Self::OutsideWindow => "image does not fit the user window",
            Self::EntryOutOfRange => "entry point is not inside an executable segment",
            Self::OutOfMemory => "out of frames for the user image",
            Self::MapFailed => "failed to map a user page",
            Self::PageMissing => "segment byte range is not backed by a page",
            Self::WritableExecutable => "shared page would be writable and executable",
            Self::BadRelocationTable => "malformed relocation table",
            Self::TooManyRelocations => "too many relocations",
            Self::RelocationOutOfRange => "relocation target is outside the image",
            Self::UnsupportedRelocation => "unsupported relocation type",
            Self::TooManyPages => "program image uses too many pages",
        }
    }
}

pub struct LoadedImage {
    pub entry: u64,
    pub base: u64,
    pub bytes: u64,
    pub relocations: usize,
    mappings: Vec<Page>,
}

impl LoadedImage {
    pub fn pages(&self) -> usize {
        self.mappings.len()
    }
}

pub struct PreparedImage {
    entry: u64,
    base: u64,
    bytes: u64,
    relocations: usize,
    pages: Vec<Page>,
}

impl PreparedImage {
    pub fn commit(self, pdpt: u64) -> Result<LoadedImage, LoadError> {
        let PreparedImage {
            entry,
            base,
            bytes,
            relocations,
            mut pages,
        } = self;
        for page in &mut pages {
            if !paging::map_user_page(pdpt, page.va, page.frame, page.writable, page.executable) {
                return Err(LoadError::MapFailed);
            }
            page.pdpt = pdpt;
            page.mapped = true;
        }
        Ok(LoadedImage {
            entry,
            base,
            bytes,
            relocations,
            mappings: pages,
        })
    }
}

struct Segment {
    header: ProgramHeader,
    vaddr: u64,
    end: u64,
}

struct Page {
    va: u64,
    frame: u64,
    pdpt: u64,
    writable: bool,
    executable: bool,
    owned: bool,
    mapped: bool,
}

impl Drop for Page {
    fn drop(&mut self) {
        if self.mapped {
            let _ = paging::unmap_user_page(self.pdpt, self.va);
        }
        if self.owned && self.frame != 0 {
            FRAME_ALLOCATOR
                .lock()
                .deallocate_frame(self.frame as *mut u8);
        }
    }
}

pub fn prepare(bytes: &[u8]) -> Result<PreparedImage, LoadError> {
    let image = ElfImage::parse(bytes).map_err(LoadError::Elf)?;
    let base = if image.is_pie() {
        pick_base(image_span(&image)?)?
    } else {
        0
    };
    let (segments, bytes_total) = collect_segments(&image, base)?;

    let entry = image
        .entry()
        .checked_add(base)
        .ok_or(LoadError::EntryOutOfRange)?;
    let entry_is_executable = segments
        .iter()
        .any(|segment| segment.header.flags & elf::PF_X != 0 && segment.contains(entry));
    if !entry_is_executable {
        return Err(LoadError::EntryOutOfRange);
    }

    let ranges: Vec<(u64, u64, u32)> = segments
        .iter()
        .map(|segment| {
            (
                align_down(segment.vaddr, PAGE_SIZE),
                align_up(segment.end, PAGE_SIZE),
                segment.header.flags,
            )
        })
        .collect();

    let mut pages = build_pages(&ranges)?;
    merge_permissions(&mut pages, &ranges)?;
    allocate_frames(&mut pages)?;

    for segment in &segments {
        copy_segment(&pages, bytes, segment)?;
    }

    let relocations = apply_relocations(&image, &pages, base)?;

    Ok(PreparedImage {
        entry,
        base,
        bytes: bytes_total,
        relocations,
        pages,
    })
}

impl Segment {
    fn contains(&self, address: u64) -> bool {
        address >= self.vaddr && address < self.end
    }
}

fn image_span(image: &ElfImage) -> Result<u64, LoadError> {
    let mut span = 0u64;
    for header in image.program_headers() {
        if header.kind != elf::PT_LOAD {
            continue;
        }
        let end = header
            .vaddr
            .checked_add(header.memsz)
            .ok_or(LoadError::OutsideWindow)?;
        span = span.max(end);
    }
    Ok(span)
}

fn collect_segments(
    image: &ElfImage,
    base: u64,
) -> Result<(Vec<Segment>, u64), LoadError> {
    let mut segments = Vec::new();
    let mut bytes_total = 0u64;
    for header in image.program_headers() {
        if header.kind != elf::PT_LOAD || header.memsz == 0 {
            continue;
        }
        let vaddr = header
            .vaddr
            .checked_add(base)
            .ok_or(LoadError::OutsideWindow)?;
        let end = vaddr
            .checked_add(header.memsz)
            .ok_or(LoadError::OutsideWindow)?;
        if vaddr < layout::IMAGE_BASE || end > layout::IMAGE_LIMIT {
            return Err(LoadError::OutsideWindow);
        }
        bytes_total = bytes_total.saturating_add(header.memsz);
        segments.push(Segment {
            header: *header,
            vaddr,
            end,
        });
    }
    Ok((segments, bytes_total))
}

fn pick_base(span: u64) -> Result<u64, LoadError> {
    let window = layout::IMAGE_LIMIT - layout::IMAGE_BASE;
    if span > window {
        return Err(LoadError::OutsideWindow);
    }
    let slots = ((window - span) / layout::ASLR_ALIGN + 1).min(layout::ASLR_SLOTS);
    let slot = timer::read_tsc() % slots;
    Ok(layout::IMAGE_BASE + slot * layout::ASLR_ALIGN)
}

fn build_pages(ranges: &[(u64, u64, u32)]) -> Result<Vec<Page>, LoadError> {
    let mut total = 0u64;
    for (start, end, _) in ranges {
        if end < start {
            return Err(LoadError::OutsideWindow);
        }
        let count = (end - start).div_ceil(PAGE_SIZE);
        total = total.checked_add(count).ok_or(LoadError::TooManyPages)?;
        if total > config::PROGRAM_PAGE_LIMIT as u64 {
            return Err(LoadError::TooManyPages);
        }
    }
    let mut pages: Vec<Page> = Vec::new();
    pages
        .try_reserve_exact(total as usize)
        .map_err(|_| LoadError::OutOfMemory)?;
    for (start, end, _) in ranges {
        let mut va = *start;
        while va < *end {
            pages.push(Page {
                va,
                frame: 0,
                pdpt: 0,
                writable: false,
                executable: false,
                owned: false,
                mapped: false,
            });
            va += PAGE_SIZE;
        }
    }
    pages.sort_unstable_by_key(|page| page.va);
    pages.dedup_by_key(|page| page.va);
    Ok(pages)
}

fn merge_permissions(pages: &mut [Page], ranges: &[(u64, u64, u32)]) -> Result<(), LoadError> {
    for (start, end, flags) in ranges {
        let mut va = *start;
        while va < *end {
            let Ok(index) = pages.binary_search_by_key(&va, |page| page.va) else {
                return Err(LoadError::PageMissing);
            };
            pages[index].writable |= flags & elf::PF_W != 0;
            pages[index].executable |= flags & elf::PF_X != 0;
            va += PAGE_SIZE;
        }
    }
    if pages.iter().any(|page| page.writable && page.executable) {
        return Err(LoadError::WritableExecutable);
    }
    Ok(())
}

fn allocate_frames(pages: &mut [Page]) -> Result<(), LoadError> {
    for page in pages.iter_mut() {
        let Some(frame) = FRAME_ALLOCATOR.lock().allocate_zeroed_frame() else {
            return Err(LoadError::OutOfMemory);
        };
        page.frame = frame as u64;
        page.owned = true;
    }
    Ok(())
}

fn copy_segment(pages: &[Page], bytes: &[u8], segment: &Segment) -> Result<(), LoadError> {
    let header = &segment.header;
    let file_end = segment
        .vaddr
        .checked_add(header.filesz)
        .ok_or(LoadError::OutsideWindow)?;
    let mut cursor = segment.vaddr;
    while cursor < segment.end {
        let page_va = align_down(cursor, PAGE_SIZE);
        let index = find_page(pages, page_va).ok_or(LoadError::PageMissing)?;
        let page_offset = (cursor - page_va) as usize;
        let chunk = core::cmp::min(PAGE_SIZE - page_offset as u64, segment.end - cursor) as usize;
        let dest = unsafe { (pages[index].frame as *mut u8).add(page_offset) };
        if cursor < file_end {
            let file_offset = header.offset + (cursor - segment.vaddr);
            let copy = core::cmp::min(chunk as u64, file_end - cursor) as usize;
            let start = file_offset as usize;
            let source = bytes
                .get(start..start + copy)
                .ok_or(LoadError::Elf(elf::ElfError::SegmentOutOfRange))?;
            unsafe {
                core::ptr::copy_nonoverlapping(source.as_ptr(), dest, copy);
            }
            if copy < chunk {
                unsafe {
                    core::ptr::write_bytes(dest.add(copy), 0, chunk - copy);
                }
            }
        } else {
            unsafe {
                core::ptr::write_bytes(dest, 0, chunk);
            }
        }
        cursor += chunk as u64;
    }
    Ok(())
}

fn find_page(pages: &[Page], va: u64) -> Option<usize> {
    pages.binary_search_by_key(&va, |page| page.va).ok()
}

fn apply_relocations(
    image: &ElfImage,
    pages: &[Page],
    base: u64,
) -> Result<usize, LoadError> {
    let Some(dynamic) = image
        .program_headers()
        .iter()
        .find(|header| header.kind == elf::PT_DYNAMIC)
    else {
        return Ok(0);
    };

    let mut rela = None;
    let mut rela_size = 0u64;
    let mut rela_entry = 0u64;
    for chunk in image
        .segment_bytes(dynamic)
        .chunks_exact(DYNAMIC_ENTRY as usize)
    {
        let tag = i64::from_le_bytes(chunk[0..8].try_into().unwrap());
        let value = u64::from_le_bytes(chunk[8..16].try_into().unwrap());
        match tag {
            elf::DT_NULL => break,
            elf::DT_RELA => rela = Some(value),
            elf::DT_RELASZ => rela_size = value,
            elf::DT_RELAENT => rela_entry = value,
            _ => {}
        }
    }

    if rela_size == 0 {
        return Ok(0);
    }
    let table = base
        .checked_add(rela.ok_or(LoadError::BadRelocationTable)?)
        .ok_or(LoadError::RelocationOutOfRange)?;
    if rela_entry != RELA_ENTRY || rela_size % RELA_ENTRY != 0 {
        return Err(LoadError::BadRelocationTable);
    }
    let count = rela_size / RELA_ENTRY;
    if count > RELOCATION_LIMIT {
        return Err(LoadError::TooManyRelocations);
    }

    let mut applied = 0usize;
    for index in 0..count {
        let at = table
            .checked_add(index * RELA_ENTRY)
            .ok_or(LoadError::RelocationOutOfRange)?;
        let offset = read_u64(pages, at)?;
        let info = read_u64(pages, at + 8)?;
        let addend = read_u64(pages, at + 16)?;
        match info as u32 {
            elf::R_X86_64_NONE => {}
            elf::R_X86_64_RELATIVE => {
                if info >> 32 != 0 {
                    return Err(LoadError::UnsupportedRelocation);
                }
                let target = base
                    .checked_add(offset)
                    .ok_or(LoadError::RelocationOutOfRange)?;
                let value = base
                    .checked_add(addend)
                    .ok_or(LoadError::RelocationOutOfRange)?;
                write_u64(pages, target, value)?;
                applied += 1;
            }
            _ => return Err(LoadError::UnsupportedRelocation),
        }
    }
    Ok(applied)
}

fn read_u64(pages: &[Page], va: u64) -> Result<u64, LoadError> {
    let page_va = align_down(va, PAGE_SIZE);
    let offset = (va - page_va) as usize;
    if offset + 8 > PAGE_SIZE as usize {
        return Err(LoadError::RelocationOutOfRange);
    }
    let index = find_page(pages, page_va).ok_or(LoadError::RelocationOutOfRange)?;
    let mut raw = [0u8; 8];
    unsafe {
        core::ptr::copy_nonoverlapping((pages[index].frame as *mut u8).add(offset), raw.as_mut_ptr(), 8);
    }
    Ok(u64::from_le_bytes(raw))
}

fn write_u64(pages: &[Page], va: u64, value: u64) -> Result<(), LoadError> {
    let page_va = align_down(va, PAGE_SIZE);
    let offset = (va - page_va) as usize;
    if offset + 8 > PAGE_SIZE as usize {
        return Err(LoadError::RelocationOutOfRange);
    }
    let index = find_page(pages, page_va).ok_or(LoadError::RelocationOutOfRange)?;
    let raw = value.to_le_bytes();
    unsafe {
        core::ptr::copy_nonoverlapping(raw.as_ptr(), (pages[index].frame as *mut u8).add(offset), 8);
    }
    Ok(())
}
