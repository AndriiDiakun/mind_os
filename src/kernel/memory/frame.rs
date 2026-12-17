#[cfg(not(test))]
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

static MEM_EVENTS: AtomicU64 = AtomicU64::new(0);

fn note_memory_change() {
    MEM_EVENTS.fetch_add(1, Ordering::Relaxed);
}

pub fn memory_events() -> u64 {
    MEM_EVENTS.load(Ordering::Relaxed)
}

#[derive(Clone, Copy)]
pub struct PhysicalMemoryRegion {
    pub start: u64,
    pub pages: u64,
}

#[derive(Clone, Copy)]
pub struct FrameStats {
    pub total: usize,
    pub allocated: usize,
    pub free: usize,
}

const PAGE_SIZE: u64 = 4096;
const FREE_NONE: u64 = u64::MAX;
const LEGACY_BYTES: u64 = PAGE_SIZE;
pub const LOW_MEMORY_LIMIT: u64 = 0x10_0000;
const LARGE_BLOCK_PAGES: usize = 512;
const LARGE_BLOCK_BYTES: u64 = LARGE_BLOCK_PAGES as u64 * PAGE_SIZE;
const NO_LARGE_REGION: usize = usize::MAX;

const fn align_down(value: u64, align: u64) -> u64 {
    value & !(align - 1)
}

fn reserve_legacy_page(region: &mut PhysicalMemoryRegion) {
    if region.start < LEGACY_BYTES && region.pages > 0 {
        region.start = LEGACY_BYTES;
        region.pages -= 1;
    }
}

pub struct FrameAllocator {
    regions: Vec<PhysicalMemoryRegion>,
    region_count: usize,
    current_region: usize,
    current_page: u64,
    allocated_frames: usize,
    free_head: u64,
    low_page: u64,
    large_region: usize,
    large_floor: Vec<u64>,
    large_free: Vec<u64>,
}

impl FrameAllocator {
    pub const fn empty() -> Self {
        Self {
            regions: Vec::new(),
            region_count: 0,
            current_region: 0,
            current_page: 0,
            allocated_frames: 0,
            free_head: FREE_NONE,
            low_page: 0,
            large_region: NO_LARGE_REGION,
            large_floor: Vec::new(),
            large_free: Vec::new(),
        }
    }

    pub fn init(&mut self, regions: &[PhysicalMemoryRegion], low_page: Option<u64>) {
        self.regions.clear();
        self.regions.extend_from_slice(regions);
        let count = self.regions.len();
        for region in &mut self.regions[..count] {
            reserve_legacy_page(region);
        }
        self.low_page = low_page.unwrap_or(0);
        if let Some(page) = low_page {
            let mut index = 0;
            while index < self.regions.len() {
                let region = self.regions[index];
                let end = region.start.saturating_add(region.pages.saturating_mul(PAGE_SIZE));
                if page < region.start || page >= end {
                    index += 1;
                    continue;
                }
                if page == region.start {
                    self.regions[index].start += PAGE_SIZE;
                    self.regions[index].pages = self.regions[index].pages.saturating_sub(1);
                } else if page + PAGE_SIZE == end {
                    self.regions[index].pages = self.regions[index].pages.saturating_sub(1);
                } else {
                    let front = (page - region.start) / PAGE_SIZE;
                    let back_start = page + PAGE_SIZE;
                    let back = (end - back_start) / PAGE_SIZE;
                    self.regions[index].pages = front;
                    self.regions.insert(
                        index + 1,
                        PhysicalMemoryRegion {
                            start: back_start,
                            pages: back,
                        },
                    );
                }
                break;
            }
        }
        self.regions.retain(|region| region.pages > 0);
        self.region_count = self.regions.len();
        self.current_region = 0;
        self.current_page = 0;
        self.allocated_frames = 0;
        self.free_head = FREE_NONE;
        self.large_region = NO_LARGE_REGION;
        self.large_free.clear();
        self.large_floor.clear();
        for region in &self.regions {
            self.large_floor
                .push(region.start.saturating_add(region.pages.saturating_mul(PAGE_SIZE)));
        }
    }

    pub fn allocate_frame(&mut self) -> Option<*mut u8> {
        if self.free_head != FREE_NONE {
            let addr = self.free_head;
            let next = unsafe { core::ptr::read_unaligned(addr as *const u64) };
            self.free_head = next;
            self.allocated_frames += 1;
            note_memory_change();
            return Some(addr as *mut u8);
        }
        let frame = self.allocate_bump(1);
        if frame.is_some() {
            note_memory_change();
        }
        frame
    }

    pub fn allocate_zeroed_frame(&mut self) -> Option<*mut u8> {
        let frame = self.allocate_frame()?;
        unsafe {
            core::ptr::write_bytes(frame, 0, PAGE_SIZE as usize);
        }
        Some(frame)
    }

    pub fn take_low_page(&mut self) -> Option<u64> {
        if self.low_page == 0 {
            return None;
        }
        note_memory_change();
        Some(core::mem::take(&mut self.low_page))
    }

    pub fn allocate_contiguous_frames(&mut self, count: usize) -> Option<*mut u8> {
        if count == 0 {
            return None;
        }
        let frames = self.allocate_bump(count as u64);
        if frames.is_some() {
            note_memory_change();
        }
        frames
    }

    pub fn allocate_large_page(&mut self) -> Option<*mut u8> {        if let Some(block) = self.large_free.pop() {
            self.allocated_frames += LARGE_BLOCK_PAGES;
            note_memory_change();
            return Some(block as *mut u8);
        }
        let mut region = if self.large_region == NO_LARGE_REGION {
            self.region_count.checked_sub(1)?
        } else {
            self.large_region
        };
        loop {
            let floor = *self.large_floor.get(region)?;
            let base = self.regions[region].start;
            let start = align_down(floor.saturating_sub(LARGE_BLOCK_BYTES), LARGE_BLOCK_BYTES);
            let bump = self.bump_address(region);
            if floor >= base.saturating_add(LARGE_BLOCK_BYTES)
                && start >= base
                && start >= bump
            {
                self.large_floor[region] = start;
                self.large_region = region;
                self.allocated_frames += LARGE_BLOCK_PAGES;
                note_memory_change();
                return Some(start as *mut u8);
            }
            if region == 0 {
                return None;
            }
            region -= 1;
        }
    }

    pub fn allocate_zeroed_large_page(&mut self) -> Option<*mut u8> {
        let block = self.allocate_large_page()?;
        unsafe {
            core::ptr::write_bytes(block, 0, LARGE_BLOCK_BYTES as usize);
        }
        Some(block)
    }

    pub fn deallocate_large_page(&mut self, block: *mut u8) -> bool {
        let addr = block as u64;
        if addr % LARGE_BLOCK_BYTES != 0 || !self.contains(addr) {
            return false;
        }
        self.allocated_frames = self.allocated_frames.saturating_sub(LARGE_BLOCK_PAGES);
        if self.large_free.try_reserve(1).is_ok() {
            self.large_free.push(addr);
        } else {
            for index in 0..LARGE_BLOCK_PAGES as u64 {
                let frame = addr + index * PAGE_SIZE;
                unsafe {
                    core::ptr::write_unaligned(frame as *mut u64, self.free_head);
                }
                self.free_head = frame;
            }
        }
        note_memory_change();
        true
    }

    pub fn deallocate_frame(&mut self, frame: *mut u8) -> bool {
        let addr = frame as u64;
        if addr % PAGE_SIZE != 0 || !self.contains(addr) {
            return false;
        }
        unsafe {
            core::ptr::write_unaligned(addr as *mut u64, self.free_head);
        }
        self.free_head = addr;
        self.allocated_frames = self.allocated_frames.saturating_sub(1);
        note_memory_change();
        true
    }

    pub fn stats(&self) -> FrameStats {
        let total = self.regions[..self.region_count]
            .iter()
            .map(|region| region.pages as usize)
            .sum();
        FrameStats {
            total,
            allocated: self.allocated_frames,
            free: total.saturating_sub(self.allocated_frames),
        }
    }

    fn allocate_bump(&mut self, count: u64) -> Option<*mut u8> {
        while self.current_region < self.region_count {
            let region = self.regions[self.current_region];
            let limit = self.bump_limit(self.current_region);
            let used = region.start + self.current_page * PAGE_SIZE;
            let remaining = limit.saturating_sub(used) / PAGE_SIZE;
            if remaining >= count {
                let addr = used;
                self.current_page += count;
                self.allocated_frames += count as usize;
                return Some(addr as *mut u8);
            }
            self.current_region += 1;
            self.current_page = 0;
        }
        None
    }

    fn region_end(&self, index: usize) -> u64 {
        let region = self.regions[index];
        region
            .start
            .saturating_add(region.pages.saturating_mul(PAGE_SIZE))
    }

    fn bump_address(&self, index: usize) -> u64 {
        let region = self.regions[index];
        if index < self.current_region {
            self.region_end(index)
        } else if index == self.current_region {
            region.start + self.current_page * PAGE_SIZE
        } else {
            region.start
        }
    }

    fn bump_limit(&self, index: usize) -> u64 {
        let end = self.region_end(index);
        self.large_floor
            .get(index)
            .copied()
            .unwrap_or(end)
            .min(end)
    }

    fn contains(&self, addr: u64) -> bool {
        self.regions[..self.region_count].iter().any(|region| {
            let end = region
                .start
                .saturating_add(region.pages.saturating_mul(PAGE_SIZE));
            addr >= region.start && addr < end
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        FrameAllocator, PhysicalMemoryRegion, LARGE_BLOCK_BYTES, LARGE_BLOCK_PAGES, PAGE_SIZE,
    };
    use std::alloc::{alloc_zeroed, dealloc, Layout};

    const PAGES: usize = 8;

    struct Arena {
        ptr: *mut u8,
        layout: Layout,
    }

    impl Arena {
        fn new() -> Self {
            let layout = Layout::from_size_align(PAGES * 4096, 4096).unwrap();
            let ptr = unsafe { alloc_zeroed(layout) };
            assert!(!ptr.is_null());
            Self { ptr, layout }
        }

        fn region(&self, pages: usize) -> PhysicalMemoryRegion {
            PhysicalMemoryRegion {
                start: self.ptr as u64,
                pages: pages as u64,
            }
        }
    }

    impl Drop for Arena {
        fn drop(&mut self) {
            unsafe { dealloc(self.ptr, self.layout) }
        }
    }

    fn allocator(arena: &Arena) -> FrameAllocator {
        let mut allocator = FrameAllocator::empty();
        allocator.init(&[arena.region(PAGES)], None);
        allocator
    }

    const LARGE_PAGES: usize = 4;

    struct LargeArena {
        ptr: *mut u8,
        layout: Layout,
    }

    impl LargeArena {
        fn new() -> Self {
            let bytes = LARGE_PAGES * LARGE_BLOCK_BYTES as usize;
            let layout = Layout::from_size_align(bytes, LARGE_BLOCK_BYTES as usize).unwrap();
            let ptr = unsafe { alloc_zeroed(layout) };
            assert!(!ptr.is_null());
            Self { ptr, layout }
        }

        fn region(&self) -> PhysicalMemoryRegion {
            PhysicalMemoryRegion {
                start: self.ptr as u64,
                pages: (LARGE_PAGES * LARGE_BLOCK_BYTES as usize / 4096) as u64,
            }
        }
    }

    impl Drop for LargeArena {
        fn drop(&mut self) {
            unsafe { dealloc(self.ptr, self.layout) }
        }
    }

    fn large_allocator(arena: &LargeArena) -> FrameAllocator {
        let mut allocator = FrameAllocator::empty();
        allocator.init(&[arena.region()], None);
        allocator
    }

    #[test]
    fn large_pages_are_aligned_and_distinct() {
        let arena = LargeArena::new();
        let mut allocator = large_allocator(&arena);
        let first = allocator.allocate_large_page().unwrap() as u64;
        let second = allocator.allocate_large_page().unwrap() as u64;
        assert_eq!(first % LARGE_BLOCK_BYTES, 0);
        assert_eq!(second % LARGE_BLOCK_BYTES, 0);
        assert_ne!(first, second);
        let base = arena.ptr as u64;
        assert!(first >= base && first + LARGE_BLOCK_BYTES <= base + 4 * LARGE_BLOCK_BYTES);
        assert!(second >= base && second + LARGE_BLOCK_BYTES <= base + 4 * LARGE_BLOCK_BYTES);
        assert_eq!(allocator.stats().allocated, 2 * LARGE_BLOCK_PAGES);
    }

    #[test]
    fn large_page_grows_down_from_the_top() {
        let arena = LargeArena::new();
        let mut allocator = large_allocator(&arena);
        let block = allocator.allocate_large_page().unwrap() as u64;
        assert_eq!(block, arena.ptr as u64 + 3 * LARGE_BLOCK_BYTES);
    }

    #[test]
    fn bump_allocation_stops_at_the_large_pool() {
        let arena = LargeArena::new();
        let mut allocator = large_allocator(&arena);
        allocator.allocate_large_page().unwrap();
        let free_pages = 3 * LARGE_BLOCK_PAGES;
        for index in 0..free_pages {
            let frame = allocator.allocate_frame().unwrap() as u64;
            assert_eq!(frame, arena.ptr as u64 + index as u64 * PAGE_SIZE);
        }
        assert_eq!(allocator.allocate_frame(), None);
        assert_eq!(allocator.stats().allocated, 4 * LARGE_BLOCK_PAGES);
    }

    #[test]
    fn freed_large_page_is_reused() {
        let arena = LargeArena::new();
        let mut allocator = large_allocator(&arena);
        let block = allocator.allocate_large_page().unwrap();
        assert!(allocator.deallocate_large_page(block));
        assert_eq!(allocator.stats().allocated, 0);
        assert_eq!(allocator.allocate_large_page().unwrap(), block);
        assert_eq!(allocator.stats().allocated, LARGE_BLOCK_PAGES);
    }

    #[test]
    fn large_pool_is_bounded_by_the_region() {
        let arena = LargeArena::new();
        let mut allocator = large_allocator(&arena);
        for _ in 0..LARGE_PAGES {
            assert!(allocator.allocate_large_page().is_some());
        }
        assert_eq!(allocator.allocate_large_page(), None);
        assert_eq!(allocator.allocate_frame(), None);
    }

    #[test]
    fn deallocate_large_rejects_foreign_blocks() {
        let arena = LargeArena::new();
        let mut allocator = large_allocator(&arena);
        let mut out_of_range = [0u8; 16];
        assert!(!allocator.deallocate_large_page(out_of_range.as_mut_ptr()));
        let unaligned = (arena.ptr as u64 + PAGE_SIZE) as *mut u8;
        assert!(!allocator.deallocate_large_page(unaligned));
    }

    #[test]
    fn init_resets_the_large_pool() {
        let arena = LargeArena::new();
        let mut allocator = large_allocator(&arena);
        for _ in 0..LARGE_PAGES {
            assert!(allocator.allocate_large_page().is_some());
        }
        allocator.init(&[arena.region()], None);
        assert_eq!(allocator.stats().allocated, 0);
        assert_eq!(
            allocator.allocate_large_page().unwrap() as u64,
            arena.ptr as u64 + 3 * LARGE_BLOCK_BYTES
        );
    }

    #[test]
    fn bump_allocation_is_sequential() {
        let arena = Arena::new();
        let mut allocator = allocator(&arena);
        let first = allocator.allocate_frame().unwrap() as u64;
        let second = allocator.allocate_frame().unwrap() as u64;
        assert_eq!(first, arena.ptr as u64);
        assert_eq!(second, first + 4096);
        assert_eq!(allocator.stats().allocated, 2);
    }

    #[test]
    fn zeroed_frame_clears_previous_contents() {
        let arena = Arena::new();
        let mut allocator = allocator(&arena);
        unsafe {
            std::ptr::write_bytes(arena.ptr, 0xAA, PAGES * 4096);
        }
        let frame = allocator.allocate_zeroed_frame().unwrap();
        let bytes = unsafe { std::slice::from_raw_parts(frame, 4096) };
        assert!(bytes.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn freed_frames_are_reused_lifo() {
        let arena = Arena::new();
        let mut allocator = allocator(&arena);
        let first = allocator.allocate_frame().unwrap();
        let second = allocator.allocate_frame().unwrap();
        assert!(allocator.deallocate_frame(first));
        assert!(allocator.deallocate_frame(second));
        assert_eq!(allocator.allocate_frame().unwrap(), second);
        assert_eq!(allocator.allocate_frame().unwrap(), first);
        let stats = allocator.stats();
        assert_eq!(stats.allocated, 2);
        assert_eq!(stats.free, PAGES - 2);
    }

    #[test]
    fn deallocate_rejects_foreign_or_unaligned_frames() {
        let arena = Arena::new();
        let mut allocator = allocator(&arena);
        let mut out_of_range = [0u8; 16];
        assert!(!allocator.deallocate_frame(out_of_range.as_mut_ptr()));
        assert!(!allocator.deallocate_frame((arena.ptr as u64 + 1) as *mut u8));
    }

    #[test]
    fn contiguous_allocation_skips_nothing() {
        let arena = Arena::new();
        let mut allocator = allocator(&arena);
        let block = allocator.allocate_contiguous_frames(4).unwrap() as u64;
        assert_eq!(block, arena.ptr as u64);
        let next = allocator.allocate_frame().unwrap() as u64;
        assert_eq!(next, block + 4 * 4096);
        assert_eq!(allocator.stats().allocated, 5);
    }

    #[test]
    fn stats_report_region_capacity() {
        let arena = Arena::new();
        let allocator = allocator(&arena);
        let stats = allocator.stats();
        assert_eq!(stats.total, PAGES);
        assert_eq!(stats.allocated, 0);
        assert_eq!(stats.free, PAGES);
    }

    #[test]
    fn init_clears_previous_state() {
        let arena = Arena::new();
        let mut allocator = allocator(&arena);
        let frame = allocator.allocate_frame().unwrap();
        assert!(allocator.deallocate_frame(frame));
        allocator.init(&[arena.region(PAGES)], None);
        let stats = allocator.stats();
        assert_eq!(stats.allocated, 0);
        assert_eq!(stats.free, PAGES);
    }

    #[test]
    fn legacy_low_page_is_never_allocated() {
        let mut allocator = FrameAllocator::empty();
        allocator.init(&[PhysicalMemoryRegion { start: 0, pages: 4 }], None);
        assert_eq!(allocator.stats().total, 3);
        assert_eq!(allocator.allocate_frame().unwrap() as u64, PAGE_SIZE);
    }

    #[test]
    fn region_above_legacy_page_is_untouched() {
        let mut allocator = FrameAllocator::empty();
        allocator.init(&[PhysicalMemoryRegion { start: PAGE_SIZE, pages: 4 }], None);
        assert_eq!(allocator.stats().total, 4);
        assert_eq!(allocator.allocate_frame().unwrap() as u64, PAGE_SIZE);
    }

    #[test]
    fn reserved_low_page_is_removed_from_the_bump_region() {
        let mut allocator = FrameAllocator::empty();
        allocator.init(&[PhysicalMemoryRegion { start: PAGE_SIZE, pages: 4 }], Some(0x2000));
        assert_eq!(allocator.take_low_page(), Some(0x2000));
        assert_eq!(allocator.take_low_page(), None);
        assert_eq!(allocator.stats().total, 3);
        assert_eq!(allocator.allocate_frame().unwrap() as u64, PAGE_SIZE);
        assert_eq!(allocator.allocate_frame().unwrap() as u64, 0x3000);
        assert_eq!(allocator.allocate_frame().unwrap() as u64, 0x4000);
    }

    #[test]
    fn a_single_page_region_disappears_when_reserved() {
        let mut allocator = FrameAllocator::empty();
        allocator.init(
            &[PhysicalMemoryRegion {
                start: PAGE_SIZE,
                pages: 1,
            }],
            Some(PAGE_SIZE),
        );
        assert_eq!(allocator.stats().total, 0);
        assert_eq!(allocator.allocate_frame(), None);
        assert_eq!(allocator.take_low_page(), Some(PAGE_SIZE));
    }
}
