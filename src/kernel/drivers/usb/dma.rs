use core::alloc::Layout;
use core::ptr::{read_volatile, write_volatile};

pub const DMA_PAGE_BYTES: usize = 4096;

pub struct DmaMemory {
    phys_base: usize,
    layout: Layout,
}

impl DmaMemory {
    pub fn new(pages: usize) -> Option<Self> {
        let layout = Layout::from_size_align(pages * DMA_PAGE_BYTES, DMA_PAGE_BYTES).ok()?;
        let base = unsafe { alloc::alloc::alloc(layout) as usize };
        if base == 0 {
            return None;
        }
        unsafe {
            for offset in 0..pages * DMA_PAGE_BYTES {
                write_volatile((base + offset) as *mut u8, 0);
            }
        }
        Some(Self {
            phys_base: base,
            layout,
        })
    }

    pub fn page(&self, index: usize) -> usize {
        self.phys_base + index * DMA_PAGE_BYTES
    }

    pub fn read_dword(&self, page: usize, offset: usize) -> u32 {
        unsafe { read_volatile((self.page(page) + offset) as *const u32) }
    }

    pub fn write_dword(&self, page: usize, offset: usize, value: u32) {
        unsafe { write_volatile((self.page(page) + offset) as *mut u32, value) }
    }
}

impl Drop for DmaMemory {
    fn drop(&mut self) {
        unsafe { alloc::alloc::dealloc(self.phys_base as *mut u8, self.layout) };
    }
}

pub fn read_dword_at(address: usize) -> u32 {
    unsafe { read_volatile(address as *const u32) }
}

pub fn write_dword_at(address: usize, value: u32) {
    unsafe { write_volatile(address as *mut u32, value) }
}
