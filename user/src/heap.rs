use core::alloc::{GlobalAlloc, Layout};
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::{brk, exit, write};

struct BumpAllocator;

static BUMP_BASE: AtomicUsize = AtomicUsize::new(0);
static BUMP_NEXT: AtomicUsize = AtomicUsize::new(0);
static BUMP_END: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for BumpAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let align = layout.align().max(1);
        let mut next = BUMP_NEXT.load(Ordering::Relaxed);
        let mut end = BUMP_END.load(Ordering::Relaxed);
        if next == 0 {
            let base = brk(0);
            if base <= 0 {
                return core::ptr::null_mut();
            }
            BUMP_BASE.store(base as usize, Ordering::Relaxed);
            next = base as usize;
            end = next;
        }
        let start = match next.checked_add(align - 1) {
            Some(value) => value & !(align - 1),
            None => return core::ptr::null_mut(),
        };
        let new_end = match start.checked_add(layout.size()) {
            Some(value) => value,
            None => return core::ptr::null_mut(),
        };
        if new_end > end {
            let request = match new_end.checked_add(4095) {
                Some(value) => value & !4095,
                None => return core::ptr::null_mut(),
            };
            let grown = brk(request as u64);
            if grown <= 0 {
                return core::ptr::null_mut();
            }
            end = grown as usize;
        }
        BUMP_NEXT.store(new_end, Ordering::Relaxed);
        BUMP_END.store(end, Ordering::Relaxed);
        start as *mut u8
    }

    unsafe fn dealloc(&self, _ptr: *mut u8, _layout: Layout) {}
}

pub fn mark() -> usize {
    let next = BUMP_NEXT.load(Ordering::Relaxed);
    if next != 0 {
        return next;
    }
    let base = brk(0);
    if base <= 0 {
        return 0;
    }
    BUMP_BASE.store(base as usize, Ordering::Relaxed);
    BUMP_NEXT.store(base as usize, Ordering::Relaxed);
    BUMP_END.store(base as usize, Ordering::Relaxed);
    base as usize
}

pub fn remaining_bytes() -> u64 {
    let base = BUMP_BASE.load(Ordering::Relaxed);
    if base == 0 {
        return mindos_common::USER_HEAP_MAX_BYTES;
    }
    let next = BUMP_NEXT.load(Ordering::Relaxed);
    let used = next.saturating_sub(base) as u64;
    mindos_common::USER_HEAP_MAX_BYTES.saturating_sub(used)
}

pub fn reset(mark: usize) {
    if mark != 0 {
        BUMP_NEXT.store(mark, Ordering::Relaxed);
    }
}

#[global_allocator]
static ALLOCATOR: BumpAllocator = BumpAllocator;

#[alloc_error_handler]
fn alloc_error(_layout: Layout) -> ! {
    write(2, b"user: out of memory\n");
    exit(101)
}
