use super::layout::flags;
use crate::kernel::memory::FRAME_ALLOCATOR;

#[derive(Clone, Copy)]
pub struct PageTable {
    phys: u64,
}

impl PageTable {
    pub fn allocate() -> Option<Self> {
        let frame = FRAME_ALLOCATOR.lock().allocate_zeroed_frame()?;
        Some(Self {
            phys: frame as u64,
        })
    }

    pub const fn from_phys(phys: u64) -> Self {
        Self { phys }
    }

    pub const fn phys(self) -> u64 {
        self.phys
    }

    pub fn entry(self, index: usize) -> u64 {
        unsafe { core::ptr::read_volatile(self.ptr().add(index)) }
    }

    pub fn set_entry(self, index: usize, value: u64) {
        unsafe {
            core::ptr::write_volatile(self.ptr().add(index), value);
        }
    }

    pub fn is_present(self, index: usize) -> bool {
        self.entry(index) & flags::PRESENT != 0
    }

    pub fn child(self, index: usize) -> Option<Self> {
        if self.is_present(index) {
            Some(Self::from_phys(self.entry(index) & flags::ADDR_MASK))
        } else {
            None
        }
    }

    pub fn link(self, index: usize, child: Self) {
        self.set_entry(
            index,
            child.phys() | flags::PRESENT | flags::WRITABLE,
        );
    }

    pub fn link_user(self, index: usize, child: Self) {
        self.set_entry(
            index,
            child.phys() | flags::PRESENT | flags::WRITABLE | flags::USER,
        );
    }

    fn ptr(self) -> *mut u64 {
        debug_assert_eq!(self.phys % 4096, 0);
        self.phys as *mut u64
    }
}
