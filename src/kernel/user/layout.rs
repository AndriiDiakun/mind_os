use crate::kernel::memory::paging::layout::{PAGE_SIZE, USER_SPACE_BYTES, USER_VA_BASE};

pub const IMAGE_BASE: u64 = USER_VA_BASE;
pub const IMAGE_LIMIT: u64 = USER_VA_BASE + 0x10_0000_0000;
pub const ASLR_ALIGN: u64 = PAGE_SIZE;
pub const ASLR_SLOTS: u64 = (IMAGE_LIMIT - IMAGE_BASE) / ASLR_ALIGN;

const _: () = assert!(ASLR_ALIGN == PAGE_SIZE);
const _: () = assert!(ASLR_SLOTS == 16_777_216);
const _: () = assert!(IMAGE_BASE % ASLR_ALIGN == 0);

pub const HEAP_BASE: u64 = IMAGE_LIMIT;
pub const HEAP_LIMIT: u64 = HEAP_BASE + super::config::HEAP_MAX_BYTES;
pub const MMAP_BASE: u64 = HEAP_LIMIT;
pub const MMAP_LIMIT: u64 = MMAP_BASE + super::config::MMAP_MAX_BYTES;

pub const STACK_TOP: u64 = USER_VA_BASE + USER_SPACE_BYTES;
pub const STACK_PAGES: usize = 64;
pub const STACK_BOTTOM: u64 = STACK_TOP - (STACK_PAGES as u64) * PAGE_SIZE;
pub const MMAP_GUARD: u64 = 0x1_0000;

const _: () = assert!(MMAP_LIMIT + MMAP_GUARD <= STACK_BOTTOM);

pub const RFLAGS_INIT: u64 = 0x202;
