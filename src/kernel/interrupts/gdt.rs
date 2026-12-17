use crate::kernel::cpu::MAX_CPUS;
use crate::kernel::memory::FRAME_ALLOCATOR;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::sync::SpinMutex;
use alloc::boxed::Box;
use core::sync::atomic::{AtomicU64, Ordering};
use x86_64::structures::gdt::{Descriptor, GlobalDescriptorTable, SegmentSelector};
use x86_64::structures::tss::TaskStateSegment;
use x86_64::structures::DescriptorTablePointer;
use x86_64::instructions::tables::{lgdt, load_tss, sgdt};
use x86_64::VirtAddr;

pub const IST_DOUBLE_FAULT: u16 = 0;
pub const IST_NMI: u16 = 1;
pub const IST_MACHINE_CHECK: u16 = 2;

#[derive(Clone, Copy)]
pub struct Selectors {
    pub kernel_code: SegmentSelector,
    pub kernel_data: SegmentSelector,
    pub user_data: SegmentSelector,
    pub user_code: SegmentSelector,
}

static SELECTORS: SpinMutex<Option<Selectors>> = SpinMutex::new(None);
static STACK_BASES: [SpinMutex<[u64; STACK_COUNT]>; MAX_CPUS] =
    [const { SpinMutex::new([0; STACK_COUNT]) }; MAX_CPUS];
static TSS_ADDR: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

pub const STACK_COUNT: usize = 4;

pub fn selectors() -> Option<Selectors> {
    *SELECTORS.lock()
}

pub const fn stack_bytes() -> u64 {
    STACK_BYTES
}

pub fn stack_ranges(index: usize) -> [u64; STACK_COUNT] {
    STACK_BASES
        .get(index)
        .map_or([0; STACK_COUNT], |bases| *bases.lock())
}

pub fn tss_range(index: usize) -> (u64, usize) {
    let address = TSS_ADDR
        .get(index)
        .map_or(0, |slot| slot.load(Ordering::Acquire));
    (address, core::mem::size_of::<TaskStateSegment>())
}

pub fn table_range() -> (u64, usize) {
    let pointer = sgdt();
    (pointer.base.as_u64(), pointer.limit as usize + 1)
}

const STACK_PAGES: usize = 4;
const STACK_BYTES: u64 = (STACK_PAGES * 4096) as u64;

struct Tables {
    gdt: &'static GlobalDescriptorTable,
    tss: &'static TaskStateSegment,
    selectors: Selectors,
    tss_selector: SegmentSelector,
    stack_bases: [u64; STACK_COUNT],
}

fn reserve_stack() -> Option<VirtAddr> {
    FRAME_ALLOCATOR
        .lock()
        .allocate_contiguous_frames(STACK_PAGES)
        .map(|ptr| VirtAddr::from_ptr(ptr) + STACK_BYTES)
}

fn build() -> Option<Tables> {
    let stacks = [
        reserve_stack()?,
        reserve_stack()?,
        reserve_stack()?,
        reserve_stack()?,
    ];
    let mut tss = TaskStateSegment::new();
    tss.privilege_stack_table[0] = stacks[0];
    tss.interrupt_stack_table[IST_DOUBLE_FAULT as usize] = stacks[1];
    tss.interrupt_stack_table[IST_NMI as usize] = stacks[2];
    tss.interrupt_stack_table[IST_MACHINE_CHECK as usize] = stacks[3];

    let mut stack_bases = [0u64; STACK_COUNT];
    for (index, top) in stacks.iter().enumerate() {
        stack_bases[index] = top.as_u64() - STACK_BYTES;
    }

    let tss: &'static TaskStateSegment = Box::leak(Box::new(tss));

    let mut gdt = GlobalDescriptorTable::new();
    let code = gdt.add_entry(Descriptor::kernel_code_segment());
    let data = gdt.add_entry(Descriptor::kernel_data_segment());
    let user_data = gdt.add_entry(Descriptor::user_data_segment());
    let user_code = gdt.add_entry(Descriptor::user_code_segment());
    let tss_selector = gdt.add_entry(Descriptor::tss_segment(tss));
    let gdt: &'static GlobalDescriptorTable = Box::leak(Box::new(gdt));

    Some(Tables {
        gdt,
        tss,
        selectors: Selectors {
            kernel_code: code,
            kernel_data: data,
            user_data,
            user_code,
        },
        tss_selector,
        stack_bases,
    })
}

fn load(tables: &Tables) {
    let raw = tables.gdt.as_raw_slice();
    unsafe {
        lgdt(&DescriptorTablePointer {
            limit: (raw.len() * 8 - 1) as u16,
            base: VirtAddr::from_ptr(raw.as_ptr()),
        });
        reload_segments(tables.selectors.kernel_code, tables.selectors.kernel_data);
        load_tss(tables.tss_selector);
    }
}

fn store(index: usize, tables: &Tables) {
    if index >= MAX_CPUS {
        return;
    }
    *STACK_BASES[index].lock() = tables.stack_bases;
    TSS_ADDR[index].store(tables.tss as *const _ as u64, Ordering::Release);
}

pub fn init() {
    let Some(tables) = build() else {
        bootlog::log("GDT: failed to allocate a TSS stack, halting\n");
        halt();
    };
    load(&tables);
    store(0, &tables);
    *SELECTORS.lock() = Some(tables.selectors);
    bootlog::log("GDT: kernel code/data segments loaded, TSS with RSP0 + 3 IST stacks active\n");
}

pub fn init_ap(index: usize) -> Option<Selectors> {
    if index >= MAX_CPUS {
        return None;
    }
    let tables = build()?;
    load(&tables);
    store(index, &tables);
    Some(tables.selectors)
}

fn halt() -> ! {
    loop {
        unsafe { core::arch::asm!("cli", "hlt", options(nomem, nostack, preserves_flags)) }
    }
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
