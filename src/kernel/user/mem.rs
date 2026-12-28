use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, Ordering};

use super::abi::{EACCES, EINVAL, ENOMEM};
use super::config;
use super::layout;
use crate::kernel::cpu::{self, MAX_CPUS};
use crate::kernel::memory::paging;
use crate::kernel::memory::paging::layout::{align_down, align_up, LARGE_PAGE_SIZE, PAGE_SIZE};
use crate::kernel::memory::FRAME_ALLOCATOR;
use crate::kernel::services::console;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MmapRegion {
    pub start: u64,
    pub pages: u64,
    pub page_size: u64,
    pub file: bool,
}

impl MmapRegion {
    const fn end(self) -> u64 {
        self.start + self.pages * self.page_size
    }

    const fn overlaps(self, start: u64, end: u64) -> bool {
        self.start < end && start < self.end()
    }
}

pub struct ProgramMemory {
    pdpt: u64,
    brk: u64,
    mapped_brk: u64,
    regions: Vec<MmapRegion>,
}

impl ProgramMemory {
    pub fn new(pdpt: u64) -> Self {
        Self {
            pdpt,
            brk: layout::HEAP_BASE,
            mapped_brk: layout::HEAP_BASE,
            regions: Vec::new(),
        }
    }

    pub const fn pdpt(&self) -> u64 {
        self.pdpt
    }

    pub fn set_brk(&mut self, addr: u64) -> Result<u64, u64> {
        if addr == 0 {
            return Ok(self.brk);
        }
        if addr < layout::HEAP_BASE || addr > layout::HEAP_LIMIT {
            return Err(ENOMEM);
        }
        let target = align_up(addr, PAGE_SIZE);
        if target > self.mapped_brk {
            let pages = (target - self.mapped_brk) / PAGE_SIZE;
            if !self.map_range(self.mapped_brk, pages, true, false) {
                return Err(ENOMEM);
            }
        } else if target < self.mapped_brk {
            let pages = (self.mapped_brk - target) / PAGE_SIZE;
            self.unmap_range(target, pages, PAGE_SIZE);
        }
        self.brk = addr;
        self.mapped_brk = target;
        Ok(addr)
    }

    pub fn mmap(
        &mut self,
        hint: u64,
        len: u64,
        writable: bool,
        executable: bool,
    ) -> Result<u64, u64> {
        if len == 0 {
            return Err(EINVAL);
        }
        if len > config::MMAP_MAX_BYTES {
            return Err(ENOMEM);
        }
        if self.regions.len() >= config::MMAP_REGION_LIMIT {
            return Err(ENOMEM);
        }
        let bytes = align_up(len, PAGE_SIZE);
        let pages = bytes / PAGE_SIZE;
        let start = if hint == 0 {
            self.find_slot(bytes, PAGE_SIZE)?
        } else {
            self.check_hint(hint, bytes)?
        };
        if !self.map_range(start, pages, writable, executable) {
            return Err(ENOMEM);
        }
        self.insert_region(start, pages, PAGE_SIZE, false);
        Ok(start)
    }

    pub fn reserve_file(&mut self, len: u64) -> Result<u64, u64> {
        if len == 0 {
            return Err(EINVAL);
        }
        if len > config::MMAP_MAX_BYTES {
            return Err(ENOMEM);
        }
        if self.regions.len() >= config::MMAP_REGION_LIMIT {
            return Err(ENOMEM);
        }
        let page_size = if len >= config::MMAP_LARGE_MIN {
            LARGE_PAGE_SIZE
        } else {
            PAGE_SIZE
        };
        let bytes = align_up(len, page_size);
        let pages = bytes / page_size;
        let start = self.find_slot(bytes, page_size)?;
        self.insert_region(start, pages, page_size, true);
        Ok(start)
    }

    pub fn fill_file_pages(&self, addr: u64, data: &[u8]) -> Result<(), u64> {
        if data.is_empty() {
            return Err(EINVAL);
        }
        let end = addr.checked_add(data.len() as u64).ok_or(EINVAL)?;
        let Some(region) = self
            .regions
            .iter()
            .find(|region| region.file && region.start <= addr && end <= region.end())
        else {
            return Err(EACCES);
        };
        let page_size = region.page_size;
        let mut done = 0usize;
        while done < data.len() {
            let va = addr + done as u64;
            let base = va & !(page_size - 1);
            let within = (va - base) as usize;
            let take = (page_size as usize - within).min(data.len() - done);
            let chunk = &data[done..done + take];
            if super::memory::is_user_mapped(base) {
                super::memory::write_user_readonly(va, chunk)?;
            } else {
                let block = if page_size == PAGE_SIZE {
                    FRAME_ALLOCATOR.lock().allocate_zeroed_frame()
                } else {
                    FRAME_ALLOCATOR.lock().allocate_zeroed_large_page()
                };
                let Some(frame) = block else {
                    return Err(ENOMEM);
                };
                unsafe {
                    core::ptr::copy_nonoverlapping(chunk.as_ptr(), frame.add(within), take);
                }
                let mapped = if page_size == PAGE_SIZE {
                    paging::map_user_page(self.pdpt, base, frame as u64, false, false)
                } else {
                    paging::map_user_large_page(self.pdpt, base, frame as u64, false, false)
                };
                if !mapped {
                    if page_size == PAGE_SIZE {
                        FRAME_ALLOCATOR.lock().deallocate_frame(frame);
                    } else {
                        FRAME_ALLOCATOR.lock().deallocate_large_page(frame);
                    }
                    return Err(ENOMEM);
                }
            }
            done += take;
        }
        Ok(())
    }

    fn insert_region(&mut self, start: u64, pages: u64, page_size: u64, file: bool) {
        let region = MmapRegion {
            start,
            pages,
            page_size,
            file,
        };
        let index = self
            .regions
            .iter()
            .position(|item| item.start > start)
            .unwrap_or(self.regions.len());
        self.regions.insert(index, region);
    }

    pub fn munmap(&mut self, addr: u64, len: u64) -> Result<(), u64> {
        if addr % PAGE_SIZE != 0 || len == 0 {
            return Err(EINVAL);
        }
        let Some(bytes) = len.checked_add(PAGE_SIZE - 1).map(|value| value & !(PAGE_SIZE - 1)) else {
            return Err(EINVAL);
        };
        let Some(end) = addr.checked_add(bytes) else {
            return Err(EINVAL);
        };
        let mut index = 0;
        while index < self.regions.len() {
            let region = self.regions[index];
            if !region.overlaps(addr, end) {
                index += 1;
                continue;
            }
            let start = region.start.max(align_down(addr, region.page_size));
            let stop = region.end().min(align_up(end, region.page_size));
            let left = if region.start < start {
                Some(MmapRegion {
                    start: region.start,
                    pages: (start - region.start) / region.page_size,
                    page_size: region.page_size,
                    file: region.file,
                })
            } else {
                None
            };
            let right = if stop < region.end() {
                Some(MmapRegion {
                    start: stop,
                    pages: (region.end() - stop) / region.page_size,
                    page_size: region.page_size,
                    file: region.file,
                })
            } else {
                None
            };
            if left.is_some() && right.is_some() && self.regions.len() >= config::MMAP_REGION_LIMIT
            {
                return Err(ENOMEM);
            }
            self.unmap_range(start, (stop - start) / region.page_size, region.page_size);
            self.regions.remove(index);
            if let Some(left) = left {
                self.regions.insert(index, left);
                index += 1;
            }
            if let Some(right) = right {
                self.regions.insert(index, right);
                index += 1;
            }
        }
        Ok(())
    }

    fn find_slot(&self, bytes: u64, align: u64) -> Result<u64, u64> {
        let mut start = align_up(layout::MMAP_BASE, align);
        for region in &self.regions {
            let Some(next) = start.checked_add(bytes) else {
                return Err(ENOMEM);
            };
            if next <= region.start {
                break;
            }
            if region.end() > start {
                start = align_up(region.end(), align);
            }
        }
        let Some(end) = start.checked_add(bytes) else {
            return Err(ENOMEM);
        };
        if end > layout::MMAP_LIMIT {
            return Err(ENOMEM);
        }
        Ok(start)
    }

    fn check_hint(&self, hint: u64, bytes: u64) -> Result<u64, u64> {
        if hint % PAGE_SIZE != 0 || hint < layout::MMAP_BASE {
            return Err(EINVAL);
        }
        let Some(end) = hint.checked_add(bytes) else {
            return Err(EINVAL);
        };
        if end > layout::MMAP_LIMIT {
            return Err(EINVAL);
        }
        if self
            .regions
            .iter()
            .any(|region| region.overlaps(hint, end))
        {
            return Err(EINVAL);
        }
        Ok(hint)
    }
}

impl Drop for ProgramMemory {
    fn drop(&mut self) {
        let small_pages = self
            .regions
            .iter()
            .filter(|region| region.page_size == PAGE_SIZE)
            .fold(0u64, |total, region| total.saturating_add(region.pages))
            .saturating_add(
                self.mapped_brk
                    .saturating_sub(layout::HEAP_BASE)
                    / PAGE_SIZE,
            );
        let notify =
            mindos_common::progress::should_show_unload(small_pages) && !console::progress_active();
        if notify {
            console::set_progress_wait(mindos_common::progress::UNLOAD);
        }
        for region in &self.regions {
            self.unmap_range(region.start, region.pages, region.page_size);
        }
        self.regions.clear();
        if self.mapped_brk > layout::HEAP_BASE {
            self.unmap_range(
                layout::HEAP_BASE,
                (self.mapped_brk - layout::HEAP_BASE) / PAGE_SIZE,
                PAGE_SIZE,
            );
        }
        if notify {
            console::clear_progress();
        }
    }
}

impl ProgramMemory {
    fn map_range(&self, start: u64, pages: u64, writable: bool, executable: bool) -> bool {
        let mut mapped = 0u64;
        while mapped < pages {
            let va = start + mapped * PAGE_SIZE;
            if !self.map_zeroed(va, writable, executable) {
                self.unmap_range(start, mapped, PAGE_SIZE);
                return false;
            }
            mapped += 1;
        }
        true
    }

    fn map_zeroed(&self, va: u64, writable: bool, executable: bool) -> bool {
        let Some(frame) = FRAME_ALLOCATOR.lock().allocate_zeroed_frame() else {
            return false;
        };
        if paging::map_user_page(self.pdpt, va, frame as u64, writable, executable) {
            true
        } else {
            FRAME_ALLOCATOR.lock().deallocate_frame(frame);
            false
        }
    }

    fn unmap_range(&self, start: u64, pages: u64, page_size: u64) {
        for index in 0..pages {
            let va = start + index * page_size;
            if page_size == PAGE_SIZE {
                if let Some(frame) = paging::unmap_user_page(self.pdpt, va) {
                    FRAME_ALLOCATOR.lock().deallocate_frame(frame as *mut u8);
                }
            } else if let Some(block) = paging::unmap_user_large_page(self.pdpt, va) {
                FRAME_ALLOCATOR.lock().deallocate_large_page(block as *mut u8);
            }
        }
    }
}

static ACTIVE: [AtomicPtr<ProgramMemory>; MAX_CPUS] =
    [const { AtomicPtr::new(core::ptr::null_mut()) }; MAX_CPUS];

pub struct MemoryGuard {
    index: usize,
    previous: *mut ProgramMemory,
}

pub fn bind(memory: &mut ProgramMemory) -> MemoryGuard {
    let index = cpu::current();
    let previous = ACTIVE[index].swap(memory as *mut ProgramMemory, Ordering::AcqRel);
    MemoryGuard { index, previous }
}

impl Drop for MemoryGuard {
    fn drop(&mut self) {
        ACTIVE[self.index].store(self.previous, Ordering::Release);
    }
}

pub fn with<R>(f: impl FnOnce(&mut ProgramMemory) -> R) -> Option<R> {
    let pointer = ACTIVE[cpu::current()].load(Ordering::Acquire);
    if pointer.is_null() {
        return None;
    }
    Some(unsafe { f(&mut *pointer) })
}
