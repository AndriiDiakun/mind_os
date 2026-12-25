pub mod frame;
pub mod heap;
pub mod paging;
pub mod regions;

pub use frame::{memory_events, FrameAllocator, PhysicalMemoryRegion};
pub use heap::{HeapSnapshot, LockedHeap, HEAP_CLASSES};

use crate::kernel::interrupts::exceptions;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::serial;
use alloc::format;
use core::sync::atomic::{AtomicU64, Ordering};
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::text::StackText;
use core::fmt::Write;
use uefi::table::boot::MemoryMap;

#[global_allocator]
pub static ALLOCATOR: LockedHeap = LockedHeap::empty();

pub static FRAME_ALLOCATOR: SpinMutex<FrameAllocator> = SpinMutex::new(FrameAllocator::empty());

pub const KERNEL_HEAP_PAGES: usize = 1024;
pub const KERNEL_HEAP_SIZE: usize = KERNEL_HEAP_PAGES * 4096;

static PHYSICAL_LIMIT: AtomicU64 = AtomicU64::new(0);

pub fn physical_limit() -> u64 {
    PHYSICAL_LIMIT.load(Ordering::Acquire)
}

pub fn init_memory(memory_map: &MemoryMap) -> Result<(), &'static str> {
    let mut limit = 0u64;
    for desc in memory_map.entries() {
        let end = desc
            .phys_start
            .saturating_add(desc.page_count.saturating_mul(4096));
        limit = limit.max(end);
    }
    PHYSICAL_LIMIT.store(limit, Ordering::Release);
    let heap = regions::heap(memory_map, KERNEL_HEAP_PAGES).ok_or(
        "Не вдалося виділити неперервний блок RAM під пул динамічної пам'яті ядра (4 MiB)",
    )?;

    unsafe {
        ALLOCATOR.init(heap.start as *mut u8, KERNEL_HEAP_SIZE);
    }
    bootlog::log(&format!(
        "MEM: heap {:#x}..{:#x}\n",
        heap.start,
        heap.end()
    ));

    let conventional = regions::conventional(memory_map, &heap);
    let low_page = regions::trampoline_page(memory_map, &heap);
    if low_page.is_none() {
        bootlog::log("MEM: no free page below 1 MiB for the AP trampoline\n");
        for desc in memory_map.entries() {
            let end = desc
                .phys_start
                .saturating_add(desc.page_count.saturating_mul(4096));
            if desc.phys_start < 0x10_0000 && end > desc.phys_start {
                bootlog::log(&format!(
                    "MEM: low {:#x}..{:#x} type {:?}\n",
                    desc.phys_start, end, desc.ty
                ));
            }
        }
    }
    let mut frame_alloc = FRAME_ALLOCATOR.lock();
    frame_alloc.init(&conventional, low_page);
    verify_frame_reuse(&mut frame_alloc)?;

    Ok(())
}

fn verify_frame_reuse(allocator: &mut FrameAllocator) -> Result<(), &'static str> {
    let first = allocator
        .allocate_zeroed_frame()
        .ok_or("Не вдалося перевірити звільнення кадрів: немає вільної RAM")?;
    let second = allocator
        .allocate_zeroed_frame()
        .ok_or("Не вдалося перевірити звільнення кадрів: немає вільної RAM")?;
    if !allocator.deallocate_frame(first) || !allocator.deallocate_frame(second) {
        return Err("Не вдалося повернути кадри в список вільних");
    }
    let reused_second = allocator.allocate_frame() == Some(second);
    let reused_first = allocator.allocate_frame() == Some(first);
    let freed = allocator.deallocate_frame(second) && allocator.deallocate_frame(first);
    if reused_second && reused_first && freed {
        Ok(())
    } else {
        Err("Список вільних кадрів не повертає кадри у зворотному порядку")
    }
}

pub fn heap_stats() -> HeapSnapshot {
    ALLOCATOR.snapshot()
}

pub fn live_bytes() -> usize {
    ALLOCATOR.live_bytes()
}

pub fn class_bytes(index: usize) -> usize {
    1usize << index.min(usize::BITS as usize - 1)
}

pub fn write_heap_detail(text: &mut impl Write, snapshot: &HeapSnapshot) -> core::fmt::Result {
    write!(
        text,
        "live {} of {} | walk {} free, {} nodes{} | lost {}",
        snapshot.live_bytes,
        snapshot.total_bytes,
        snapshot.walk_free,
        snapshot.walk_nodes,
        if snapshot.walk_ok { "" } else { " (cycle)" },
        snapshot.lost_bytes
    )?;
    if snapshot.corrupt {
        write!(text, " | corrupt")?;
    }
    for index in 0..HEAP_CLASSES {
        let blocks = snapshot.live_blocks[index];
        if blocks > 0 {
            write!(text, " | {}B x{}", class_bytes(index), blocks)?;
        }
    }
    Ok(())
}

pub fn heap_detail<'a>(buffer: &'a mut [u8]) -> Option<&'a str> {
    let snapshot = ALLOCATOR.try_snapshot()?;
    let mut text = StackText::new(buffer);
    let _ = write_heap_detail(&mut text, &snapshot);
    Some(text.finish())
}

fn write_heap_lines(snapshot: &HeapSnapshot, mut emit: impl FnMut(&str)) {
    let mut buffer = [0u8; 160];
    let mut text = StackText::new(&mut buffer);
    let _ = write!(
        text,
        "live {} of {} | walk {} free, {} nodes{} | lost {}{}",
        snapshot.live_bytes,
        snapshot.total_bytes,
        snapshot.walk_free,
        snapshot.walk_nodes,
        if snapshot.walk_ok { "" } else { " (cycle)" },
        snapshot.lost_bytes,
        if snapshot.corrupt { " | corrupt" } else { "" }
    );
    emit(text.as_str());

    let mut buffer = [0u8; 96];
    let mut text = StackText::new(&mut buffer);
    let mut any = false;
    for index in 0..HEAP_CLASSES {
        let bytes = snapshot.live_class_bytes[index];
        if bytes == 0 {
            continue;
        }
        if any && write!(text, " ").is_err() {
            break;
        }
        if write!(text, "{}B:{}B", class_bytes(index), bytes).is_err() {
            break;
        }
        any = true;
        if text.as_str().len() >= 80 {
            emit(text.as_str());
            text = StackText::new(&mut buffer);
            any = false;
        }
    }
    if any {
        emit(text.as_str());
    }
}

pub fn report_alloc_error(size: usize, align: usize) -> ! {
    let snapshot = ALLOCATOR.try_snapshot().unwrap_or(HeapSnapshot::empty());
    let mut buffer = [0u8; 192];
    let mut text = StackText::new(&mut buffer);
    let _ = write!(
        text,
        "kernel memory pool exhausted: {} bytes (align {})",
        size, align
    );
    let message = text.as_str();
    let mut detail_buffer = [0u8; 512];
    let mut detail_text = StackText::new(&mut detail_buffer);
    let _ = write_heap_detail(&mut detail_text, &snapshot);
    let detail = detail_text.as_str();

    serial::write_str("\nPANIC: ");
    serial::write_str(message);
    serial::write_str("\n");
    serial::write_str("HEAP: ");
    serial::write_str(detail);
    serial::write_str("\n");
    write_heap_lines(&snapshot, |line| {
        serial::write_str("HEAP: ");
        serial::write_str(line);
        serial::write_str("\n");
    });

    if exceptions::framebuffer_present() {
        exceptions::panic_screen(
            Some(message),
            Some(detail),
            "kernel/memory/heap.rs",
            0,
        );
    }
    exceptions::halt_forever()
}
