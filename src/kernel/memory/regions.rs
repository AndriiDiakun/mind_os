use alloc::vec::Vec;
use uefi::table::boot::{MemoryMap, MemoryType};

use super::PhysicalMemoryRegion;

const PAGE_SIZE: u64 = 4096;

#[derive(Clone, Copy)]
pub struct HeapReservation {
    pub start: u64,
    pub pages: u64,
}

impl HeapReservation {
    pub fn end(&self) -> u64 {
        self.start.saturating_add(self.pages.saturating_mul(PAGE_SIZE))
    }
}

fn without_legacy(start: u64, pages: u64) -> (u64, u64) {
    if start < PAGE_SIZE && pages > 0 {
        (PAGE_SIZE, pages - 1)
    } else {
        (start, pages)
    }
}

fn push_region(regions: &mut Vec<PhysicalMemoryRegion>, start: u64, pages: u64) {
    if pages > 0 {
        regions.push(PhysicalMemoryRegion { start, pages });
    }
}

const DMA_LIMIT: u64 = 0x1_0000_0000;
const LOW_MEMORY_END: u64 = 0x10_0000;

pub fn heap(memory_map: &MemoryMap, pages: usize) -> Option<HeapReservation> {
    let wanted = pages as u64;
    let mut safe_low: Option<(u64, HeapReservation)> = None;
    let mut low: Option<(u64, HeapReservation)> = None;
    let mut any: Option<(u64, HeapReservation)> = None;
    for desc in memory_map.entries() {
        if desc.ty != MemoryType::CONVENTIONAL {
            continue;
        }
        let (start, available) = without_legacy(desc.phys_start, desc.page_count);
        if available < wanted {
            continue;
        }
        let end = start.saturating_add(wanted.saturating_mul(PAGE_SIZE));
        let candidate = HeapReservation { start, pages: wanted };
        if end <= DMA_LIMIT {
            if start >= LOW_MEMORY_END
                && safe_low.map_or(true, |(best, _)| available > best)
            {
                safe_low = Some((available, candidate));
            }
            if low.map_or(true, |(best, _)| available > best) {
                low = Some((available, candidate));
            }
        }
        if any.map_or(true, |(best, _)| available > best) {
            any = Some((available, candidate));
        }
    }
    safe_low
        .or(low)
        .or(any)
        .map(|(_, reservation)| reservation)
}

const TRAMPOLINE_TOP: u64 = 0x9F000;

pub fn trampoline_page(memory_map: &MemoryMap, heap: &HeapReservation) -> Option<u64> {
    let heap_end = heap.end();
    let mut best = None;
    for desc in memory_map.entries() {
        if !matches!(
            desc.ty,
            MemoryType::CONVENTIONAL | MemoryType::BOOT_SERVICES_DATA | MemoryType::BOOT_SERVICES_CODE
        ) {
            continue;
        }
        let start = desc.phys_start.max(PAGE_SIZE);
        let end = desc
            .phys_start
            .saturating_add(desc.page_count.saturating_mul(PAGE_SIZE))
            .min(TRAMPOLINE_TOP);
        if end <= start {
            continue;
        }
        let page = (end - PAGE_SIZE) & !(PAGE_SIZE - 1);
        if page < start || (page >= heap.start && page < heap_end) {
            continue;
        }
        if best.map_or(true, |current| page > current) {
            best = Some(page);
        }
    }
    best
}

pub fn conventional(memory_map: &MemoryMap, heap: &HeapReservation) -> Vec<PhysicalMemoryRegion> {    let heap_end = heap.end();
    let mut regions = Vec::new();
    for desc in memory_map.entries() {
        if desc.ty != MemoryType::CONVENTIONAL {
            continue;
        }
        let (start, pages) = without_legacy(desc.phys_start, desc.page_count);
        if pages == 0 {
            continue;
        }
        let end = start.saturating_add(pages.saturating_mul(PAGE_SIZE));
        if heap.start >= start && heap_end <= end {
            push_region(&mut regions, start, (heap.start - start) / PAGE_SIZE);
            push_region(&mut regions, heap_end, (end - heap_end) / PAGE_SIZE);
        } else {
            push_region(&mut regions, start, pages);
        }
    }
    regions
}

pub fn executable(
    memory_map: &MemoryMap,
    image_base: u64,
    image_size: u64,
) -> Vec<PhysicalMemoryRegion> {
    let mut regions = Vec::new();
    for desc in memory_map.entries() {
        if matches!(
            desc.ty,
            MemoryType::LOADER_CODE | MemoryType::RUNTIME_SERVICES_CODE | MemoryType::PAL_CODE
        ) {
            push_region(&mut regions, desc.phys_start, desc.page_count);
        }
    }
    if let Some((start, pages)) = super::paging::layout::image_span(image_base, image_size) {
        push_region(&mut regions, start, pages);
    }
    regions
}

pub fn mmio(memory_map: &MemoryMap) -> Vec<PhysicalMemoryRegion> {
    let mut regions = Vec::new();
    for desc in memory_map.entries() {
        if matches!(desc.ty, MemoryType::MMIO | MemoryType::MMIO_PORT_SPACE) {
            push_region(&mut regions, desc.phys_start, desc.page_count);
        }
    }
    regions
}
