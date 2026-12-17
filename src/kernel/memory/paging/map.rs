use super::layout::{
    align_down, align_up, entry_is_device, entry_matches, flags, pd_index, pdpt_index, pml4_index,
    pt_index, user_large_page_entry, user_large_page_physical, user_page_entry, user_page_physical,
    user_table_physical, MemoryKind, KPTI_DATA_VA, PAGE_ENTRIES, PAGE_SIZE, IDENTITY_MIN_BYTES,
    LARGE_PAGE_SIZE, PDPT_SPAN, PML4_SPAN, USER_VA_BASE,
};
use super::table::PageTable;
use crate::kernel::cpu::MAX_CPUS;
use crate::kernel::memory::{PhysicalMemoryRegion, FRAME_ALLOCATOR};
use alloc::vec::Vec;

const NO_PAGE: u64 = u64::MAX;
const REASON_MAP: u8 = 1;
const REASON_SPLIT: u8 = 2;
const REASON_TABLE: u8 = 3;
const REASON_CACHE: u8 = 4;
const REASON_UNMAP: u8 = 5;
const REASON_EXEC: u8 = 6;

pub struct Mapper {
    pml4: PageTable,
    user_roots: [Option<PageTable>; MAX_CPUS],
    identity_end: u64,
    extra_pages: u64,
    nx: bool,
    exec_regions: Vec<PhysicalMemoryRegion>,
    mmio_count: usize,
    changed_start: u64,
    changed_end: u64,
    changed_reason: u8,
}

impl Mapper {
    pub fn build(
        phys_top: u64,
        exec_regions: &[PhysicalMemoryRegion],
        mmio_regions: &[PhysicalMemoryRegion],
        nx: bool,
    ) -> Option<Self> {
        let pml4 = PageTable::allocate()?;
        let mut mapper = Self {
            pml4,
            user_roots: [None; MAX_CPUS],
            identity_end: 0,
            extra_pages: 0,
            nx,
            exec_regions: exec_regions.to_vec(),
            mmio_count: mmio_regions.len(),
            changed_start: NO_PAGE,
            changed_end: 0,
            changed_reason: 0,
        };
        mapper.identity_end = align_up(phys_top.max(IDENTITY_MIN_BYTES), LARGE_PAGE_SIZE);
        mapper.map_contiguous(mapper.identity_end, mmio_regions)?;
        Some(mapper)
    }

    pub const fn pml4(&self) -> PageTable {
        self.pml4
    }

    pub const fn identity_end(&self) -> u64 {
        self.identity_end
    }

    pub const fn extra_pages(&self) -> u64 {
        self.extra_pages
    }

    pub const fn nx(&self) -> bool {
        self.nx
    }

    pub fn exec_count(&self) -> usize {
        self.exec_regions.len()
    }

    pub const fn mmio_count(&self) -> usize {
        self.mmio_count
    }

    pub fn map_kernel_page(&mut self, va: u64, frame: u64, writable: bool, executable: bool) -> bool {
        Self::map_supervisor_page(self.pml4, va, frame, writable, executable, self.nx).is_some()
    }

    pub fn build_user_root(
        &mut self,
        cpu: usize,
        ranges: &[super::KptiRange],
        kpti_data: u64,
    ) -> Option<PageTable> {
        if cpu >= self.user_roots.len() {
            return None;
        }
        let user = PageTable::allocate()?;
        for range in ranges {
            if range.len == 0 {
                continue;
            }
            let end = align_up(range.start.checked_add(range.len)?, PAGE_SIZE);
            let mut page = align_down(range.start, PAGE_SIZE);
            while page < end {
                Self::map_supervisor_page(
                    user,
                    page,
                    page,
                    range.writable,
                    range.executable,
                    self.nx,
                )?;
                let next = page.saturating_add(PAGE_SIZE);
                if next <= page {
                    break;
                }
                page = next;
            }
        }
        Self::map_supervisor_page(user, KPTI_DATA_VA, kpti_data, true, false, self.nx)?;
        for index in 1..MAX_CPUS {
            let va = KPTI_DATA_VA + index as u64 * PAGE_SIZE;
            let frame = kpti_data + index as u64 * PAGE_SIZE;
            Self::map_supervisor_page(user, va, frame, true, false, self.nx)?;
        }
        self.user_roots[cpu] = Some(user);
        Some(user)
    }

    pub fn take_changed_range(&mut self) -> Option<(u64, u64, u8)> {
        if self.changed_start >= self.changed_end {
            return None;
        }
        let range = (self.changed_start, self.changed_end, self.changed_reason);
        self.changed_start = NO_PAGE;
        self.changed_end = 0;
        self.changed_reason = 0;
        Some(range)
    }

    fn note_change(&mut self, page: u64, reason: u8) {
        let end = page.saturating_add(LARGE_PAGE_SIZE);
        if self.changed_start >= self.changed_end {
            self.changed_start = page;
            self.changed_end = end;
        } else {
            self.changed_start = self.changed_start.min(page);
            self.changed_end = self.changed_end.max(end);
        }
        self.changed_reason = reason;
    }

    pub fn ensure_range(&mut self, addr: u64, len: u64) -> bool {
        self.ensure(addr, len, MemoryKind::Normal)
    }

    pub fn ensure_device_range(&mut self, addr: u64, len: u64) -> bool {
        self.ensure(addr, len, MemoryKind::Device)
    }

    pub fn ensure_write_combining_range(&mut self, addr: u64, len: u64) -> bool {
        self.ensure(addr, len, MemoryKind::WriteCombining)
    }

    pub fn make_executable(&mut self, va: u64) -> bool {
        let page = align_down(va, PAGE_SIZE);
        let Some(pdpt) = Self::present_child(self.pml4, pml4_index(page)) else {
            return false;
        };
        let Some(pd) = Self::present_child(pdpt, pdpt_index(page)) else {
            return false;
        };
        let index = pd_index(page);
        let entry = pd.entry(index);
        if entry & flags::PRESENT == 0 {
            return false;
        }
        if entry & flags::LARGE != 0 && entry & flags::NX == 0 {
            return true;
        }
        let pt = if entry & flags::LARGE == 0 {
            PageTable::from_phys(entry & flags::ADDR_MASK)
        } else {
            let Some(pt) = PageTable::allocate() else {
                return false;
            };
            let base = entry & flags::ADDR_MASK;
            let shared = entry & !(flags::ADDR_MASK | flags::LARGE | flags::NX);
            for sub in 0..PAGE_ENTRIES {
                pt.set_entry(sub, base + sub as u64 * PAGE_SIZE | shared);
            }
            pd.set_entry(index, pt.phys() | shared);
            pt
        };
        let target = pt_index(page);
        let value = pt.entry(target);
        if value & flags::PRESENT == 0 {
            return false;
        }
        if value & flags::NX == 0 && entry & flags::NX == 0 {
            return true;
        }
        pt.set_entry(target, value & !flags::NX);
        self.note_change(align_down(page, LARGE_PAGE_SIZE), REASON_EXEC);
        true
    }

    pub fn set_user_entry(&mut self, cpu: usize, entry: u64) -> u64 {
        let Some(user) = self.user_roots.get(cpu).copied().flatten() else {
            return 0;
        };
        let index = pml4_index(USER_VA_BASE);
        let previous = user.entry(index);
        if previous != entry {
            user.set_entry(index, entry);
        }
        previous
    }

    pub fn set_kernel_user_entry(&mut self, entry: u64) -> u64 {
        let index = pml4_index(USER_VA_BASE);
        let previous = self.pml4.entry(index);
        if previous != entry {
            self.pml4.set_entry(index, entry);
        }
        previous
    }

    fn user_pdpt(pdpt: u64) -> Option<PageTable> {
        if pdpt == 0 {
            None
        } else {
            Some(PageTable::from_phys(pdpt))
        }
    }

    pub fn map_user_page(
        &mut self,
        pdpt: u64,
        va: u64,
        frame: u64,
        writable: bool,
        executable: bool,
    ) -> bool {
        let page = align_down(va, PAGE_SIZE);
        let Some(pdpt) = Self::user_pdpt(pdpt) else {
            return false;
        };
        let Some(pd) = Self::ensure_user_child(pdpt, pdpt_index(page)) else {
            return false;
        };
        let Some(pt) = Self::ensure_user_child(pd, pd_index(page)) else {
            return false;
        };
        let index = pt_index(page);
        let Some(value) = user_page_entry(
            pt.entry(index),
            frame,
            writable,
            executable,
            self.nx,
        ) else {
            return false;
        };
        pt.set_entry(index, value);
        self.note_change(page, REASON_MAP);
        true
    }

    pub fn translate_user(&self, pdpt: u64, va: u64, write: bool) -> Option<u64> {
        let pdpt = Self::user_pdpt(pdpt)?;
        let pdpt_entry = pdpt.entry(pdpt_index(va));
        let pd = PageTable::from_phys(user_table_physical(pdpt_entry, self.identity_end)?);
        let pd_entry = pd.entry(pd_index(va));
        if pd_entry & flags::LARGE != 0 {
            return user_large_page_physical(pd_entry, va, write, self.identity_end);
        }
        let pt = PageTable::from_phys(user_table_physical(pd_entry, self.identity_end)?);
        user_page_physical(pt.entry(pt_index(va)), va, write, self.identity_end)
    }

    pub fn map_user_large_page(
        &mut self,
        pdpt: u64,
        va: u64,
        block: u64,
        writable: bool,
        executable: bool,
    ) -> bool {
        let page = align_down(va, LARGE_PAGE_SIZE);
        let Some(pdpt) = Self::user_pdpt(pdpt) else {
            return false;
        };
        let Some(pd) = Self::ensure_user_child(pdpt, pdpt_index(page)) else {
            return false;
        };
        let index = pd_index(page);
        let Some(value) = user_large_page_entry(
            pd.entry(index),
            block,
            writable,
            executable,
            self.nx,
        ) else {
            return false;
        };
        pd.set_entry(index, value);
        self.note_change(page, REASON_MAP);
        true
    }

    pub fn unmap_user_large_page(&mut self, pdpt: u64, va: u64) -> Option<u64> {
        let page = align_down(va, LARGE_PAGE_SIZE);
        let pdpt = Self::user_pdpt(pdpt)?;
        let pdpt_entry = pdpt.entry(pdpt_index(page));
        if pdpt_entry & flags::PRESENT == 0 || pdpt_entry & flags::LARGE != 0 {
            return None;
        }
        let pd = PageTable::from_phys(pdpt_entry & flags::ADDR_MASK);
        let index = pd_index(page);
        let entry = pd.entry(index);
        if entry & flags::PRESENT == 0 || entry & flags::LARGE == 0 {
            return None;
        }
        pd.set_entry(index, 0);
        self.note_change(page, REASON_UNMAP);
        Self::trim_empty_pd(pdpt, page);
        Some(entry & flags::LARGE_ADDR_MASK)
    }

    pub fn unmap_user_page(&mut self, pdpt: u64, va: u64) -> Option<u64> {
        let page = align_down(va, PAGE_SIZE);
        let pdpt = Self::user_pdpt(pdpt)?;
        let pdpt_entry = pdpt.entry(pdpt_index(page));
        if pdpt_entry & flags::PRESENT == 0 || pdpt_entry & flags::LARGE != 0 {
            return None;
        }
        let pd = PageTable::from_phys(pdpt_entry & flags::ADDR_MASK);
        let pd_entry = pd.entry(pd_index(page));
        if pd_entry & flags::PRESENT == 0 || pd_entry & flags::LARGE != 0 {
            return None;
        }
        let pt = PageTable::from_phys(pd_entry & flags::ADDR_MASK);
        let index = pt_index(page);
        let page_entry = pt.entry(index);
        if page_entry & flags::PRESENT == 0 {
            return None;
        }
        pt.set_entry(index, 0);
        self.note_change(page, REASON_UNMAP);
        self.trim_user_tables(pdpt, page);
        Some(page_entry & flags::ADDR_MASK)
    }

    fn trim_user_tables(&mut self, pdpt: PageTable, page: u64) {
        let pdpt_entry = pdpt.entry(pdpt_index(page));
        if pdpt_entry & flags::PRESENT == 0 || pdpt_entry & flags::LARGE != 0 {
            return;
        }
        let pd = PageTable::from_phys(pdpt_entry & flags::ADDR_MASK);
        let pd_entry = pd.entry(pd_index(page));
        if pd_entry & flags::PRESENT == 0 || pd_entry & flags::LARGE != 0 {
            return;
        }
        let pt = PageTable::from_phys(pd_entry & flags::ADDR_MASK);
        if !Self::table_empty(pt) {
            return;
        }
        pd.set_entry(pd_index(page), 0);
        Self::release_table(pt);
        Self::trim_empty_pd(pdpt, page);
    }

    fn trim_empty_pd(pdpt: PageTable, page: u64) {
        let pdpt_entry = pdpt.entry(pdpt_index(page));
        if pdpt_entry & flags::PRESENT == 0 || pdpt_entry & flags::LARGE != 0 {
            return;
        }
        let pd = PageTable::from_phys(pdpt_entry & flags::ADDR_MASK);
        if !Self::table_empty(pd) {
            return;
        }
        pdpt.set_entry(pdpt_index(page), 0);
        Self::release_table(pd);
    }

    fn table_empty(table: PageTable) -> bool {
        (0..PAGE_ENTRIES).all(|index| table.entry(index) & flags::PRESENT == 0)
    }

    fn release_table(table: PageTable) {
        FRAME_ALLOCATOR
            .lock()
            .deallocate_frame(table.phys() as *mut u8);
    }

    fn ensure(&mut self, addr: u64, len: u64, kind: MemoryKind) -> bool {
        if len == 0 {
            return true;
        }
        let Some(end) = addr.checked_add(len) else {
            return false;
        };
        let mut page = align_down(addr, LARGE_PAGE_SIZE);
        while page < end {
            if !self.ensure_page(page, kind) {
                return false;
            }
            let next = page.saturating_add(LARGE_PAGE_SIZE);
            if next <= page {
                break;
            }
            page = next;
        }
        true
    }

    fn map_contiguous(
        &mut self,
        top: u64,
        mmio_regions: &[PhysicalMemoryRegion],
    ) -> Option<()> {
        let mut pml4_base = 0u64;
        while pml4_base < top {
            let pdpt = Self::ensure_child(self.pml4, pml4_index(pml4_base))?;
            let pdpt_end = pml4_base.saturating_add(PML4_SPAN).min(top);
            let mut pdpt_base = pml4_base;
            while pdpt_base < pdpt_end {
                let pd = Self::ensure_child(pdpt, pdpt_index(pdpt_base))?;
                let pd_end = pdpt_base.saturating_add(PDPT_SPAN).min(top);
                let mut page = pdpt_base;
                while page < pd_end {
                    let index = pd_index(page);
                    if !pd.is_present(index) {
                        let kind = if overlaps(mmio_regions, page, LARGE_PAGE_SIZE) {
                            MemoryKind::Device
                        } else {
                            MemoryKind::Normal
                        };
                        pd.set_entry(index, page | self.page_flags(page, kind) | flags::LARGE);
                        self.note_change(page, REASON_MAP);
                    }
                    let next = page.saturating_add(LARGE_PAGE_SIZE);
                    if next <= page {
                        break;
                    }
                    page = next;
                }
                let next = pdpt_base.saturating_add(PDPT_SPAN);
                if next <= pdpt_base {
                    break;
                }
                pdpt_base = next;
            }
            let next = pml4_base.saturating_add(PML4_SPAN);
            if next <= pml4_base {
                break;
            }
            pml4_base = next;
        }
        Some(())
    }

    fn ensure_page(&mut self, page: u64, kind: MemoryKind) -> bool {
        let Some(pdpt) = Self::ensure_child(self.pml4, pml4_index(page)) else {
            return false;
        };
        let Some(pd) = Self::ensure_child(pdpt, pdpt_index(page)) else {
            return false;
        };
        let index = pd_index(page);
        let entry = pd.entry(index);
        if entry & flags::PRESENT == 0 {
            pd.set_entry(index, page | self.page_flags(page, kind) | flags::LARGE);
            self.extra_pages += 1;
            self.note_change(page, REASON_MAP);
            return true;
        }
        if !kind.is_io() {
            return true;
        }
        if entry & flags::LARGE != 0 {
            if entry_matches(entry, kind) {
                return true;
            }
            if kind == MemoryKind::WriteCombining && entry_is_device(entry) {
                pd.set_entry(index, page | self.page_flags(page, kind) | flags::LARGE);
                self.note_change(page, REASON_CACHE);
                return true;
            }
            self.split_large_page(pd, index, page, kind)
        } else {
            self.mark_page_table(pd, index, page, kind)
        }
    }

    fn split_large_page(&mut self, pd: PageTable, index: usize, page: u64, kind: MemoryKind) -> bool {
        let Some(pt) = PageTable::allocate() else {
            return false;
        };
        for sub in 0..PAGE_ENTRIES {
            let addr = page + sub as u64 * PAGE_SIZE;
            pt.set_entry(sub, addr | self.page_flags(addr, kind));
        }
        pd.set_entry(index, pt.phys() | flags::PRESENT | flags::WRITABLE);
        self.note_change(page, REASON_SPLIT);
        true
    }

    fn mark_page_table(&mut self, pd: PageTable, index: usize, page: u64, kind: MemoryKind) -> bool {
        let Some(pt) = pd.child(index) else {
            return false;
        };
        let mut changed = false;
        for sub in 0..PAGE_ENTRIES {
            let addr = page + sub as u64 * PAGE_SIZE;
            let value = addr | self.page_flags(addr, kind);
            if pt.entry(sub) != value {
                pt.set_entry(sub, value);
                changed = true;
            }
        }
        if changed {
            self.note_change(page, REASON_TABLE);
        }
        true
    }

    fn page_flags(&self, addr: u64, kind: MemoryKind) -> u64 {
        let mut value = flags::PRESENT | flags::WRITABLE | kind.cache_flags();
        if self.nx && (kind.is_io() || !self.executable(addr)) {
            value |= flags::NX;
        }
        value
    }

    fn executable(&self, addr: u64) -> bool {
        let page_end = addr.saturating_add(LARGE_PAGE_SIZE);
        self.exec_regions.iter().any(|region| {
            let region_end = region
                .start
                .saturating_add(region.pages.saturating_mul(PAGE_SIZE));
            addr < region_end && region.start < page_end
        })
    }

    fn ensure_child(parent: PageTable, index: usize) -> Option<PageTable> {
        match parent.child(index) {
            Some(table) => Some(table),
            None => {
                let table = PageTable::allocate()?;
                parent.link(index, table);
                Some(table)
            }
        }
    }

    fn ensure_user_child(parent: PageTable, index: usize) -> Option<PageTable> {
        let entry = parent.entry(index);
        if entry & flags::PRESENT == 0 {
            let table = PageTable::allocate()?;
            parent.link_user(index, table);
            return Some(table);
        }
        if entry & flags::LARGE != 0 {
            return None;
        }
        if entry & flags::USER == 0 {
            parent.set_entry(index, entry | flags::USER);
        }
        Some(PageTable::from_phys(entry & flags::ADDR_MASK))
    }

    fn present_child(parent: PageTable, index: usize) -> Option<PageTable> {
        let entry = parent.entry(index);
        if entry & flags::PRESENT == 0 || entry & flags::LARGE != 0 {
            return None;
        }
        Some(PageTable::from_phys(entry & flags::ADDR_MASK))
    }

    fn ensure_table_child(parent: PageTable, index: usize) -> Option<PageTable> {
        let entry = parent.entry(index);
        if entry & flags::PRESENT == 0 {
            let table = PageTable::allocate()?;
            parent.link(index, table);
            return Some(table);
        }
        if entry & flags::LARGE != 0 {
            return None;
        }
        Some(PageTable::from_phys(entry & flags::ADDR_MASK))
    }

    fn map_supervisor_page(
        root: PageTable,
        va: u64,
        frame: u64,
        writable: bool,
        executable: bool,
        nx: bool,
    ) -> Option<()> {
        let page = align_down(va, PAGE_SIZE);
        let pdpt = Self::ensure_table_child(root, pml4_index(page))?;
        let pd = Self::ensure_table_child(pdpt, pdpt_index(page))?;
        let pt = Self::ensure_table_child(pd, pd_index(page))?;
        let mut value = (frame & flags::ADDR_MASK) | flags::PRESENT;
        if writable {
            value |= flags::WRITABLE;
        }
        if nx && !executable {
            value |= flags::NX;
        }
        pt.set_entry(pt_index(page), value);
        Some(())
    }
}

fn overlaps(regions: &[PhysicalMemoryRegion], addr: u64, len: u64) -> bool {
    let end = addr.saturating_add(len);
    regions.iter().any(|region| {
        let region_end = region
            .start
            .saturating_add(region.pages.saturating_mul(PAGE_SIZE));
        region.start < end && addr < region_end
    })
}
