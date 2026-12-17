use super::layout::{flags, PAGE_ENTRIES};
use super::table::PageTable;
use crate::kernel::memory::FRAME_ALLOCATOR;

pub struct UserTables {
    pdpt: PageTable,
}

impl UserTables {
    pub fn new() -> Option<Self> {
        Some(Self {
            pdpt: PageTable::allocate()?,
        })
    }

    pub const fn pdpt(&self) -> u64 {
        self.pdpt.phys()
    }
}

impl Drop for UserTables {
    fn drop(&mut self) {
        for pdpt_index in 0..PAGE_ENTRIES {
            let pdpt_entry = self.pdpt.entry(pdpt_index);
            if pdpt_entry & flags::PRESENT == 0 || pdpt_entry & flags::LARGE != 0 {
                continue;
            }
            let pd = PageTable::from_phys(pdpt_entry & flags::ADDR_MASK);
            for pd_index in 0..PAGE_ENTRIES {
                let pd_entry = pd.entry(pd_index);
                if pd_entry & flags::PRESENT == 0 || pd_entry & flags::LARGE != 0 {
                    continue;
                }
                release(PageTable::from_phys(pd_entry & flags::ADDR_MASK));
            }
            release(pd);
        }
        release(self.pdpt);
    }
}

fn release(table: PageTable) {
    FRAME_ALLOCATOR
        .lock()
        .deallocate_frame(table.phys() as *mut u8);
}
