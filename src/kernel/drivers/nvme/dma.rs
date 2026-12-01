use crate::kernel::drivers::block::SECTOR_SIZE;
use crate::kernel::memory::FRAME_ALLOCATOR;
use super::regs::{
    CompletionEntry, SubmissionEntry, IO_QUEUE_ENTRIES, QUEUE_ENTRY_CQ_BYTES,
    QUEUE_ENTRY_SQ_BYTES,
};

pub const PAGE_BYTES: usize = 4096;
pub const MAX_IN_FLIGHT: usize = 8;
pub const SLOT_PAGES: usize = 32;
pub const SLOT_BYTES: usize = SLOT_PAGES * PAGE_BYTES;
pub const SLOT_SECTORS: u32 = (SLOT_BYTES / SECTOR_SIZE) as u32;

const _: () = assert!(MAX_IN_FLIGHT < IO_QUEUE_ENTRIES as usize);

const PAGE_ADMIN_SQ: usize = 0;
const PAGE_ADMIN_CQ: usize = 1;
const PAGE_IO_SQ: usize = 2;
const PAGE_IO_CQ: usize = 3;
const PAGE_IDENTIFY: usize = 4;
const PAGE_PRP: usize = 5;
const PAGE_BOUNCE: usize = PAGE_PRP + MAX_IN_FLIGHT;
const MEMORY_PAGES: usize = PAGE_BOUNCE + MAX_IN_FLIGHT * SLOT_PAGES;
const MEMORY_BYTES: usize = MEMORY_PAGES * PAGE_BYTES;

pub struct DmaMemory {
    base: usize,
}

impl DmaMemory {
    pub fn new() -> Option<Self> {
        let base = FRAME_ALLOCATOR
            .lock()
            .allocate_contiguous_frames(MEMORY_PAGES)? as usize;
        unsafe { core::ptr::write_bytes(base as *mut u8, 0, MEMORY_BYTES) };
        Some(Self { base })
    }

    fn page(&self, index: usize) -> usize {
        self.base + index * PAGE_BYTES
    }

    pub fn admin_sq_entry(&self, index: usize) -> *mut SubmissionEntry {
        (self.page(PAGE_ADMIN_SQ) + index * QUEUE_ENTRY_SQ_BYTES) as *mut SubmissionEntry
    }

    pub fn admin_cq_entry(&self, index: usize) -> *const CompletionEntry {
        (self.page(PAGE_ADMIN_CQ) + index * QUEUE_ENTRY_CQ_BYTES) as *const CompletionEntry
    }

    pub fn io_sq_entry(&self, index: usize) -> *mut SubmissionEntry {
        (self.page(PAGE_IO_SQ) + index * QUEUE_ENTRY_SQ_BYTES) as *mut SubmissionEntry
    }

    pub fn io_cq_entry(&self, index: usize) -> *const CompletionEntry {
        (self.page(PAGE_IO_CQ) + index * QUEUE_ENTRY_CQ_BYTES) as *const CompletionEntry
    }

    pub fn io_sq_address(&self) -> u64 {
        self.page(PAGE_IO_SQ) as u64
    }

    pub fn io_cq_address(&self) -> u64 {
        self.page(PAGE_IO_CQ) as u64
    }

    pub fn identify_ptr(&self) -> *mut u8 {
        self.page(PAGE_IDENTIFY) as *mut u8
    }

    pub fn identify_address(&self) -> u64 {
        self.page(PAGE_IDENTIFY) as u64
    }

    pub fn slot_ptr(&self, slot: usize) -> *mut u8 {
        (self.page(PAGE_BOUNCE + slot * SLOT_PAGES)) as *mut u8
    }

    pub fn slot_address(&self, slot: usize) -> u64 {
        self.page(PAGE_BOUNCE + slot * SLOT_PAGES) as u64
    }

    pub fn prp_second(&self, slot: usize, bytes: usize) -> u64 {
        let pages = bytes.div_ceil(PAGE_BYTES);
        let base = self.slot_address(slot);
        if pages <= 1 {
            return 0;
        }
        if pages == 2 {
            return base + PAGE_BYTES as u64;
        }
        let list = self.page(PAGE_PRP + slot) as *mut u64;
        for index in 1..pages {
            unsafe {
                core::ptr::write_volatile(list.add(index - 1), base + (index * PAGE_BYTES) as u64);
            }
        }
        list as u64
    }
}
