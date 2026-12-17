use core::alloc::{GlobalAlloc, Layout};
use core::ptr::null_mut;
use crate::kernel::utils::sync::SpinMutex;

struct FreeBlock {
    size: usize,
    next: *mut FreeBlock,
}

const HEADER_BYTES: usize = core::mem::size_of::<FreeBlock>();
const BLOCK_ALIGN: usize = HEADER_BYTES;
const _: () = assert!(BLOCK_ALIGN.is_power_of_two());
const WALK_LIMIT: usize = 1 << 14;
pub const HEAP_CLASSES: usize = 32;

#[derive(Clone, Copy)]
pub struct HeapSnapshot {
    pub live_bytes: usize,
    pub total_bytes: usize,
    pub walk_free: usize,
    pub walk_nodes: usize,
    pub walk_ok: bool,
    pub corrupt: bool,
    pub lost_bytes: usize,
    pub live_blocks: [u32; HEAP_CLASSES],
    pub live_class_bytes: [usize; HEAP_CLASSES],
}

impl HeapSnapshot {
    pub const fn empty() -> Self {
        Self {
            live_bytes: 0,
            total_bytes: 0,
            walk_free: 0,
            walk_nodes: 0,
            walk_ok: true,
            corrupt: false,
            lost_bytes: 0,
            live_blocks: [0; HEAP_CLASSES],
            live_class_bytes: [0; HEAP_CLASSES],
        }
    }
}

fn class_of(size: usize) -> usize {
    if size == 0 {
        return 0;
    }
    let bits = usize::BITS - (size - 1).leading_zeros();
    (bits as usize).min(HEAP_CLASSES - 1)
}

fn block_size(size: usize) -> usize {
    let size = size.max(HEADER_BYTES);
    (size + BLOCK_ALIGN - 1) & !(BLOCK_ALIGN - 1)
}

pub struct LinkedListAllocator {
    head: *mut FreeBlock,
    total_bytes: usize,
    start: usize,
    live_bytes: usize,
    lost_bytes: usize,
    live_blocks: [u32; HEAP_CLASSES],
    live_class_bytes: [usize; HEAP_CLASSES],
    corrupt: bool,
}

unsafe impl Send for LinkedListAllocator {}

impl LinkedListAllocator {
    pub const fn empty() -> Self {
        Self {
            head: null_mut(),
            total_bytes: 0,
            start: 0,
            live_bytes: 0,
            lost_bytes: 0,
            live_blocks: [0; HEAP_CLASSES],
            live_class_bytes: [0; HEAP_CLASSES],
            corrupt: false,
        }
    }

    pub unsafe fn init(&mut self, heap_start: *mut u8, heap_size: usize) {
        let raw = heap_start as usize;
        let start = (raw + BLOCK_ALIGN - 1) & !(BLOCK_ALIGN - 1);
        let size = heap_size.saturating_sub(start - raw);
        self.start = start;
        self.live_bytes = 0;
        self.lost_bytes = 0;
        self.live_blocks = [0; HEAP_CLASSES];
        self.live_class_bytes = [0; HEAP_CLASSES];
        self.corrupt = false;
        if size < HEADER_BYTES {
            self.head = null_mut();
            self.total_bytes = 0;
            return;
        }
        let block_ptr = start as *mut FreeBlock;
        (*block_ptr).size = size;
        (*block_ptr).next = null_mut();
        self.head = block_ptr;
        self.total_bytes = size;
    }

    pub fn alloc(&mut self, layout: Layout) -> *mut u8 {
        let align = layout.align().max(BLOCK_ALIGN);
        let size = block_size(layout.size());
        let limit = self.node_limit();

        let mut current: *mut *mut FreeBlock = &mut self.head;
        let mut steps = 0usize;
        loop {
            let block_ptr = unsafe { *current };
            if block_ptr.is_null() {
                break;
            }
            steps += 1;
            if steps > limit {
                self.corrupt = true;
                return null_mut();
            }
            unsafe {
                let raw_addr = block_ptr as usize;
                let aligned_addr = (raw_addr + align - 1) & !(align - 1);
                let padding = aligned_addr - raw_addr;
                let total_needed = padding + size;

                if (*block_ptr).size >= total_needed {
                    let next_block = (*block_ptr).next;
                    let remaining_size = (*block_ptr).size - total_needed;
                    let mut tail = next_block;
                    if remaining_size >= HEADER_BYTES {
                        let tail_ptr = (aligned_addr + size) as *mut FreeBlock;
                        (*tail_ptr).size = remaining_size;
                        (*tail_ptr).next = next_block;
                        tail = tail_ptr;
                    } else {
                        self.lost_bytes = self.lost_bytes.saturating_add(remaining_size);
                    }
                    if padding >= HEADER_BYTES {
                        (*block_ptr).size = padding;
                        (*block_ptr).next = tail;
                    } else {
                        self.lost_bytes = self.lost_bytes.saturating_add(padding);
                        *current = tail;
                    }

                    self.account(size);
                    return aligned_addr as *mut u8;
                }

                current = &mut (*block_ptr).next;
            }
        }

        null_mut()
    }

    pub fn dealloc(&mut self, ptr: *mut u8, layout: Layout) {
        if ptr.is_null() {
            return;
        }
        let size = block_size(layout.size());
        let address = ptr as usize;
        let end = self.start.saturating_add(self.total_bytes);
        if address < self.start
            || address.saturating_add(size) > end
            || address % BLOCK_ALIGN != 0
        {
            self.corrupt = true;
            return;
        }
        let block = ptr as *mut FreeBlock;
        if self.free_contains(block) {
            self.corrupt = true;
            return;
        }
        unsafe {
            (*block).size = size;
            self.insert_sorted(block);
            self.coalesce();
        }
        self.unaccount(size);
    }

    fn account(&mut self, size: usize) {
        let class = class_of(size);
        self.live_bytes = self.live_bytes.saturating_add(size);
        self.live_blocks[class] = self.live_blocks[class].saturating_add(1);
        self.live_class_bytes[class] = self.live_class_bytes[class].saturating_add(size);
    }

    fn unaccount(&mut self, size: usize) {
        let class = class_of(size);
        self.live_bytes = self.live_bytes.saturating_sub(size);
        self.live_blocks[class] = self.live_blocks[class].saturating_sub(1);
        self.live_class_bytes[class] = self.live_class_bytes[class].saturating_sub(size);
    }

    fn node_limit(&self) -> usize {
        self.total_bytes / BLOCK_ALIGN + 1
    }

    fn free_contains(&self, block: *mut FreeBlock) -> bool {
        let limit = self.node_limit();
        let mut current = self.head;
        let mut steps = 0usize;
        while !current.is_null() {
            if current == block {
                return true;
            }
            steps += 1;
            if steps > limit {
                return false;
            }
            unsafe {
                current = (*current).next;
            }
        }
        false
    }

    unsafe fn insert_sorted(&mut self, block: *mut FreeBlock) {
        let limit = self.node_limit();
        let mut previous: *mut FreeBlock = null_mut();
        let mut current = self.head;
        let mut steps = 0usize;
        while !current.is_null() {
            steps += 1;
            if steps > limit {
                self.corrupt = true;
                return;
            }
            if current as usize > block as usize {
                break;
            }
            previous = current;
            current = (*current).next;
        }
        (*block).next = current;
        if previous.is_null() {
            self.head = block;
        } else {
            (*previous).next = block;
        }
    }

    unsafe fn coalesce(&mut self) {
        let limit = self.node_limit();
        let mut steps = 0usize;
        let mut current = self.head;
        while !current.is_null() {
            steps += 1;
            if steps > limit {
                self.corrupt = true;
                return;
            }
            let next = (*current).next;
            if !next.is_null() && current as usize + (*current).size == next as usize {
                (*current).size += (*next).size;
                (*current).next = (*next).next;
            } else {
                current = next;
            }
        }
    }

    fn walk(&self) -> (usize, usize, bool) {
        let mut free = 0usize;
        let mut nodes = 0usize;
        let mut current = self.head;
        while !current.is_null() {
            if nodes >= WALK_LIMIT {
                return (free, nodes, false);
            }
            unsafe {
                free = free.saturating_add((*current).size);
                current = (*current).next;
            }
            nodes += 1;
        }
        (free, nodes, true)
    }

    pub fn snapshot(&self) -> HeapSnapshot {
        let (walk_free, walk_nodes, walk_ok) = self.walk();
        HeapSnapshot {
            live_bytes: self.live_bytes,
            total_bytes: self.total_bytes,
            walk_free,
            walk_nodes,
            walk_ok,
            corrupt: self.corrupt,
            lost_bytes: self.lost_bytes,
            live_blocks: self.live_blocks,
            live_class_bytes: self.live_class_bytes,
        }
    }
}

pub struct LockedHeap(pub SpinMutex<LinkedListAllocator>);

impl LockedHeap {
    pub const fn empty() -> Self {
        Self(SpinMutex::new(LinkedListAllocator::empty()))
    }

    pub unsafe fn init(&self, heap_start: *mut u8, heap_size: usize) {
        self.0.lock().init(heap_start, heap_size);
    }

    pub fn snapshot(&self) -> HeapSnapshot {
        self.0.lock().snapshot()
    }

    pub fn try_snapshot(&self) -> Option<HeapSnapshot> {
        self.0.try_lock().map(|guard| guard.snapshot())
    }

    pub fn live_bytes(&self) -> usize {
        self.0.try_lock().map_or(0, |guard| guard.live_bytes)
    }
}

unsafe impl GlobalAlloc for LockedHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.0.lock().alloc(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        self.0.lock().dealloc(ptr, layout)
    }
}
