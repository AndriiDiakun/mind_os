use alloc::format;
use alloc::vec::Vec;

use crate::kernel::image;
use crate::kernel::interrupts::{gdt, idt};
use crate::kernel::memory::paging::layout::PAGE_SIZE;
use crate::kernel::memory::paging::{self, KptiRange};
use crate::kernel::user::{entry, syscall};
use crate::kernel::utils::bootlog;
use crate::kernel::utils::sync::SpinMutex;

static IMAGE_RANGES: SpinMutex<Vec<KptiRange>> = SpinMutex::new(Vec::new());

pub fn init(image_base: u64, image_size: u64) -> Result<(), &'static str> {
    let mut ranges = image_ranges(image_base, image_size)?;
    push_range(&mut ranges, idt::table_range(), false, false);
    *IMAGE_RANGES.lock() = ranges;
    let ranges = cpu_ranges(0)?;
    let user = paging::init_cpu_root(0, &ranges).ok_or("paging: cannot build the user page tables")?;
    bootlog::log(&format!(
        "KPTI: user CR3 {:#x}, kernel CR3 {:#x}, {} protected range(s)\n",
        user,
        paging::kernel_cr3(),
        ranges.len()
    ));
    Ok(())
}

pub fn enable_cpu(index: usize) -> Result<(), &'static str> {
    let ranges = cpu_ranges(index)?;
    let user = paging::init_cpu_root(index, &ranges).ok_or("paging: cannot build the user page tables")?;
    bootlog::log(&format!("KPTI: cpu {} user CR3 {:#x}\n", index, user));
    Ok(())
}

fn cpu_ranges(index: usize) -> Result<Vec<KptiRange>, &'static str> {
    let mut ranges = {
        let image = IMAGE_RANGES.lock();
        if image.is_empty() {
            return Err("the kernel image ranges are unavailable");
        }
        image.clone()
    };
    push_range(&mut ranges, gdt::table_range(), false, false);
    push_range(&mut ranges, gdt::tss_range(index), true, false);
    for base in gdt::stack_ranges(index) {
        push_identity(&mut ranges, base, gdt::stack_bytes(), true, false);
    }
    if let Some((base, pages)) = syscall::stack_range(index) {
        push_identity(&mut ranges, base, pages as u64 * PAGE_SIZE, true, false);
    }
    if let Some((base, pages)) = entry::stack_range(index) {
        push_identity(&mut ranges, base, pages as u64 * PAGE_SIZE, true, false);
    }
    Ok(ranges)
}

fn push_range(ranges: &mut Vec<KptiRange>, range: (u64, usize), writable: bool, executable: bool) {
    push_identity(ranges, range.0, range.1 as u64, writable, executable);
}

fn push_identity(
    ranges: &mut Vec<KptiRange>,
    start: u64,
    len: u64,
    writable: bool,
    executable: bool,
) {
    if start == 0 || len == 0 {
        return;
    }
    ranges.push(KptiRange {
        start,
        len,
        writable,
        executable,
    });
}

fn image_ranges(base: u64, size: u64) -> Result<Vec<KptiRange>, &'static str> {
    if base == 0 || size == 0 {
        return Err("kernel image bounds are unavailable");
    }
    let bytes = unsafe { core::slice::from_raw_parts(base as *const u8, size as usize) };
    let mut ranges = Vec::new();
    for section in image::sections(bytes)? {
        let start = base
            .checked_add(section.offset)
            .ok_or("kernel image section address overflow")?;
        ranges.push(KptiRange {
            start,
            len: section.len,
            writable: section.writable,
            executable: section.executable,
        });
    }
    Ok(ranges)
}
