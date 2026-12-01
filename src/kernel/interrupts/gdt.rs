use crate::kernel::memory::FRAME_ALLOCATOR;
use crate::kernel::utils::bootlog;
use alloc::boxed::Box;
use x86_64::structures::gdt::{Descriptor, GlobalDescriptorTable, SegmentSelector};
use x86_64::structures::tss::TaskStateSegment;
use x86_64::structures::DescriptorTablePointer;
use x86_64::instructions::tables::{lgdt, load_tss};
use x86_64::VirtAddr;

pub const IST_DOUBLE_FAULT: u16 = 0;
pub const IST_NMI: u16 = 1;
pub const IST_MACHINE_CHECK: u16 = 2;

const STACK_PAGES: usize = 4;
const STACK_BYTES: u64 = (STACK_PAGES * 4096) as u64;

fn reserve_stack() -> VirtAddr {
    match FRAME_ALLOCATOR
        .lock()
        .allocate_contiguous_frames(STACK_PAGES)
    {
        Some(ptr) => VirtAddr::from_ptr(ptr) + STACK_BYTES,
        None => {
            bootlog::log("GDT: failed to allocate a TSS stack, halting\n");
            loop {
                unsafe { core::arch::asm!("cli", "hlt", options(nomem, nostack, preserves_flags)) }
            }
        }
    }
}

pub fn init() {
    let mut tss = TaskStateSegment::new();
    tss.privilege_stack_table[0] = reserve_stack();
    tss.interrupt_stack_table[IST_DOUBLE_FAULT as usize] = reserve_stack();
    tss.interrupt_stack_table[IST_NMI as usize] = reserve_stack();
    tss.interrupt_stack_table[IST_MACHINE_CHECK as usize] = reserve_stack();

    let tss: &'static TaskStateSegment = Box::leak(Box::new(tss));

    let mut gdt = GlobalDescriptorTable::new();
    let code = gdt.add_entry(Descriptor::kernel_code_segment());
    let data = gdt.add_entry(Descriptor::kernel_data_segment());
    let tss_sel = gdt.add_entry(Descriptor::tss_segment(tss));

    let gdt: &'static GlobalDescriptorTable = Box::leak(Box::new(gdt));
    let raw = gdt.as_raw_slice();
    unsafe {
        lgdt(&DescriptorTablePointer {
            limit: (raw.len() * 8 - 1) as u16,
            base: VirtAddr::from_ptr(raw.as_ptr()),
        });
        reload_segments(code, data);
        load_tss(tss_sel);
    }

    bootlog::log("GDT: kernel code/data segments loaded, TSS with RSP0 + 3 IST stacks active\n");
}

unsafe fn reload_segments(code: SegmentSelector, data: SegmentSelector) {
    core::arch::asm!(
        "push {code}",
        "lea {ret_addr}, [rip + 2f]",
        "push {ret_addr}",
        "retfq",
        "2:",
        "mov ds, {data:x}",
        "mov es, {data:x}",
        "mov ss, {data:x}",
        code = in(reg) code.0 as u64,
        data = in(reg) data.0,
        ret_addr = out(reg) _,
        options(nostack)
    );
}
