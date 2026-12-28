use crate::kernel::cpu::MAX_CPUS;
use crate::kernel::drivers::cpu;
use crate::kernel::interrupts::{apic, gdt, idt};
use crate::kernel::kpti as root_kpti;
use crate::kernel::memory::paging::{self, kpti};
use crate::kernel::memory::FRAME_ALLOCATOR;
use crate::kernel::user::{entry, syscall};
use crate::kernel::utils::{acpi, bootlog, timer};
use alloc::format;
use alloc::vec::Vec;
use core::arch::global_asm;
use core::sync::atomic::{fence, AtomicBool, AtomicU32, Ordering};

const MADT_SIGNATURE: u32 = u32::from_le_bytes(*b"APIC");
const MADT_ENTRIES_OFFSET: usize = 44;
const MAX_APS: usize = 31;
const TRAMPOLINE_LIMIT: u64 = crate::kernel::memory::frame::LOW_MEMORY_LIMIT;
const REAL_OFFSET: usize = 0x000;
const PROTECTED_OFFSET: usize = 0x100;
const LONG_OFFSET: usize = 0x200;
const GDT_OFFSET: usize = 0x300;
const GDTR_OFFSET: usize = 0x328;
const PML4_OFFSET: usize = 0x400;
const ENTRY_OFFSET: usize = 0x408;
const STACK_OFFSET: usize = 0x410;
const CPU_OFFSET: usize = 0x418;
const NX_OFFSET: usize = 0x41C;
const FAR_POINTER_OFFSET: usize = 0x420;
const PAGE_OFFSET: usize = 0x428;
const BOOT_STACK_PAGES: usize = 16;
const ICR_INIT_ASSERT: u32 = 0x0000_C500;
const ICR_INIT_DEASSERT: u32 = 0x0000_8500;
const ICR_STARTUP: u32 = 0x0000_0600;
const INIT_DELAY_US: u64 = 10_000;
const SIPI_DELAY_US: u64 = 200;
const ONLINE_WAIT_MS: u64 = 500;
const FALLBACK_SPIN_LIMIT: u64 = 300_000_000;

enum ApStart {
    Online,
    Skipped,
    TimedOut,
}

struct Slot {
    online: AtomicBool,
}

impl Slot {
    const fn new() -> Self {
        Self {
            online: AtomicBool::new(false),
        }
    }
}

static SLOTS: [Slot; MAX_APS] = [const { Slot::new() }; MAX_APS];
static AP_COUNT: AtomicU32 = AtomicU32::new(0);

pub fn ap_count() -> usize {
    AP_COUNT.load(Ordering::Acquire) as usize
}

global_asm!(
    ".section .text",
    ".balign 16",
    ".global ap_real_start",
    "ap_real_start:",
    ".code16",
    "cli",
    "cld",
    "mov ax, cs",
    "mov ds, ax",
    "mov es, ax",
    "mov ss, ax",
    ".byte 0xE4, 0x92",
    ".byte 0x0C, 0x02",
    ".byte 0x24, 0xFE",
    ".byte 0xE6, 0x92",
    ".byte 0x66, 0x0F, 0x01, 0x16",
    ".word 0x0328",
    ".byte 0x66, 0x0F, 0x20, 0xC0",
    ".byte 0x66, 0x83, 0xC8, 0x01",
    ".byte 0x66, 0x0F, 0x22, 0xC0",
    ".byte 0x66, 0xEA",
    ".long 0x00000100",
    ".word 0x0008",
    ".global ap_real_end",
    "ap_real_end:",
    ".balign 16",
    ".global ap_protected_start",
    "ap_protected_start:",
    ".code32",
    "mov ax, 0x10",
    "mov ds, ax",
    "mov ss, ax",
    "mov es, ax",
    "mov fs, ax",
    "mov gs, ax",
    "mov ebx, dword ptr [0x0400]",
    "mov cr3, ebx",
    "mov eax, cr4",
    "or eax, 0x20",
    "mov cr4, eax",
    "mov ecx, 0xC0000080",
    "rdmsr",
    "or eax, 0x100",
    "cmp dword ptr [0x041C], 0",
    "je 1f",
    "or eax, 0x800",
    "1:",
    "wrmsr",
    "mov eax, cr0",
    "and eax, 0x9FFFFFFF",
    "or eax, 0x80010001",
    "mov cr0, eax",
    "mov edx, dword ptr [0x0428]",
    ".byte 0xFF, 0x2D",
    ".long 0x00000420",
    ".global ap_protected_end",
    "ap_protected_end:",
    ".balign 16",
    ".global ap_long_start",
    "ap_long_start:",
    ".code64",
    "mov rax, qword ptr [rdx + 0x0408]",
    "mov rdi, qword ptr [rdx + 0x0410]",
    "mov esi, dword ptr [rdx + 0x0418]",
    "mov rdx, cr0",
    "and rdx, -13",
    "or rdx, 0x22",
    "mov cr0, rdx",
    "mov rdx, cr4",
    "or rdx, 0x600",
    "mov cr4, rdx",
    "mov rsp, rdi",
    "mov rdi, rsi",
    "xor rbp, rbp",
    "cld",
    "cli",
    "jmp rax",
    ".global ap_long_end",
    "ap_long_end:",
    ".code64",
);

extern "C" {
    static ap_real_start: u8;
    static ap_real_end: u8;
    static ap_protected_start: u8;
    static ap_protected_end: u8;
    static ap_long_start: u8;
    static ap_long_end: u8;
}

pub fn init(rsdp: u64) {
    let Some(madt) = acpi::find_table(rsdp, MADT_SIGNATURE) else {
        bootlog::log("SMP: MADT not found, staying on the boot CPU\n");
        return;
    };
    let mut ids = collect(madt);
    ids.sort_unstable();
    ids.dedup();
    let detected = ids.len().max(1);
    let boot_id = apic::lapic_id_full();
    let mut targets: Vec<u32> = ids.into_iter().filter(|id| *id != boot_id).collect();
    if targets.is_empty() {
        bootlog::log(&format!("SMP: {} CPU detected, single-core mode\n", detected));
        return;
    }
    if targets.len() > MAX_APS {
        targets.truncate(MAX_APS);
        bootlog::log(&format!(
            "SMP: {}, cpu slots are limited to {}\n",
            detected, MAX_APS
        ));
    }
    bootlog::log(&format!(
        "SMP: {} CPU(s) detected, starting {} application processor(s)\n",
        detected,
        targets.len()
    ));
    let Some(page) = trampoline_page() else {
        return;
    };
    let kernel_cr3 = kernel_cr3();
    let entry = ap_entry as *const () as u64;
    let nx = paging::snapshot().nx;
    for (offset, apic_id) in targets.iter().enumerate() {
        match start(offset + 1, *apic_id, page, kernel_cr3, entry, nx) {
            ApStart::TimedOut => {
                bootlog::log("SMP: an AP timed out, stopping further starts to keep the trampoline intact\n");
                break;
            }
            ApStart::Online | ApStart::Skipped => {}
        }
    }
    let online = SLOTS
        .iter()
        .take(targets.len())
        .filter(|slot| slot.online.load(Ordering::Acquire))
        .count();
    bootlog::log(&format!(
        "SMP: {} of {} application processor(s) online\n",
        online,
        targets.len()
    ));
}

fn collect(madt: u64) -> Vec<u32> {
    let Some(length) = acpi::table_length(acpi::read_table_u32(madt, 4), MADT_ENTRIES_OFFSET) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    let mut offset = MADT_ENTRIES_OFFSET;
    while crate::kernel::utils::acpi_table::entry_end(offset, 2, length).is_some() {
        let entry_type = acpi::read_table_u8(madt, offset);
        let entry_len = acpi::read_table_u8(madt, offset + 1) as usize;
        if entry_len < 2 {
            break;
        }
        let Some(next) = crate::kernel::utils::acpi_table::entry_end(offset, entry_len, length) else {
            break;
        };
        let entry = madt + offset as u64;
        match entry_type {
            0 if entry_len >= 8 => {
                if acpi::read_table_u32(entry, 4) & 1 != 0 {
                    ids.push(u32::from(acpi::read_table_u8(entry, 3)));
                }
            }
            9 if entry_len >= 12 => {
                if acpi::read_table_u32(entry, 8) & 1 != 0 {
                    ids.push(acpi::read_table_u32(entry, 4));
                }
            }
            _ => {}
        }
        offset = next;
    }
    ids
}

fn kernel_cr3() -> u64 {
    let stored = kpti::kernel_cr3();
    if stored != 0 {
        stored
    } else {
        paging::snapshot().cr3
    }
}

fn trampoline_page() -> Option<u64> {
    let reserved = FRAME_ALLOCATOR.lock().take_low_page();
    let frame = match reserved {
        Some(page) => page,
        None => {
            let Some(frame) = FRAME_ALLOCATOR.lock().allocate_zeroed_frame() else {
                bootlog::log("SMP: no frame for the AP trampoline, staying on 1 CPU\n");
                return None;
            };
            let frame = frame as u64;
            if frame < 0x1000 || frame >= TRAMPOLINE_LIMIT {
                FRAME_ALLOCATOR.lock().deallocate_frame(frame as *mut u8);
                bootlog::log(&format!(
                    "SMP: no page below 1 MiB for the AP trampoline ({:#x}), staying on 1 CPU\n",
                    frame
                ));
                return None;
            }
            frame
        }
    };
    unsafe {
        core::ptr::write_bytes(frame as *mut u8, 0, 4096);
    }
    if !paging::ensure_executable_page(frame) {
        bootlog::log(&format!(
            "SMP: trampoline page {:#x} cannot be made executable, staying on 1 CPU\n",
            frame
        ));
        return None;
    }
    bootlog::log(&format!("SMP: AP trampoline page {:#x}\n", frame));
    Some(frame)
}

fn start(index: usize, apic_id: u32, page: u64, kernel_cr3: u64, entry: u64, nx: bool) -> ApStart {
    let stack = FRAME_ALLOCATOR
        .lock()
        .allocate_contiguous_frames(BOOT_STACK_PAGES);
    let Some(stack) = stack else {
        bootlog::log(&format!(
            "SMP: cpu {} has no boot stack, skipped\n",
            index
        ));
        return ApStart::Skipped;
    };
    let top = stack as u64 + (BOOT_STACK_PAGES * 4096) as u64 - 8;
    if !build_page(page, kernel_cr3, entry, top, index as u32, nx) {
        bootlog::log(&format!(
            "SMP: cpu {} trampoline cannot encode its state, skipped\n",
            index
        ));
        return ApStart::Skipped;
    }
    SLOTS[index - 1].online.store(false, Ordering::Release);
    fence(Ordering::SeqCst);
    let vector = (page >> 12) as u32;
    if !apic::send_ipi(apic_id, ICR_INIT_ASSERT) {
        bootlog::log(&format!(
            "SMP: cpu {} INIT was rejected (apic id {})\n",
            index, apic_id
        ));
        return ApStart::Skipped;
    }
    delay_us(INIT_DELAY_US);
    let _ = apic::send_ipi(apic_id, ICR_INIT_DEASSERT);
    delay_us(SIPI_DELAY_US);
    let _ = apic::send_ipi(apic_id, ICR_STARTUP | vector);
    delay_us(SIPI_DELAY_US);
    let _ = apic::send_ipi(apic_id, ICR_STARTUP | vector);
    if !wait_online(index) {
        bootlog::log(&format!(
            "SMP: cpu {} did not start (apic id {})\n",
            index, apic_id
        ));
        return ApStart::TimedOut;
    }
    bootlog::log(&format!(
        "SMP: cpu {} online (apic id {})\n",
        index, apic_id
    ));
    ApStart::Online
}

fn build_page(
    page: u64,
    kernel_cr3: u64,
    entry: u64,
    stack_top: u64,
    cpu: u32,
    nx: bool,
) -> bool {
    if page > u64::from(u32::MAX) || kernel_cr3 > u64::from(u32::MAX) {
        return false;
    }
    if stack_top > u64::from(u32::MAX) {
        return false;
    }
    let destination = page as *mut u8;
    let real = unsafe { blob(core::ptr::addr_of!(ap_real_start), core::ptr::addr_of!(ap_real_end)) };
    let protected = unsafe {
        blob(
            core::ptr::addr_of!(ap_protected_start),
            core::ptr::addr_of!(ap_protected_end),
        )
    };
    let long = unsafe {
        blob(
            core::ptr::addr_of!(ap_long_start),
            core::ptr::addr_of!(ap_long_end),
        )
    };
    unsafe {
        if !install(real, destination, REAL_OFFSET, PROTECTED_OFFSET)
            || !install(protected, destination, PROTECTED_OFFSET, LONG_OFFSET)
            || !install(long, destination, LONG_OFFSET, GDT_OFFSET)
        {
            return false;
        }
        let base = page as u32;
        write_u64(destination, GDT_OFFSET, 0);
        write_u64(destination, GDT_OFFSET + 8, descriptor(base, 0xFFFFF, 0x9A, 0xC));
        write_u64(destination, GDT_OFFSET + 16, descriptor(base, 0xFFFFF, 0x92, 0xC));
        write_u64(destination, GDT_OFFSET + 24, descriptor(0, 0xFFFFF, 0x9A, 0xA));
        write_u64(destination, GDT_OFFSET + 32, descriptor(0, 0xFFFFF, 0x92, 0xC));
        write_u16(destination, GDTR_OFFSET, 39);
        write_u32(destination, GDTR_OFFSET + 2, base + GDT_OFFSET as u32);
        write_u64(destination, PML4_OFFSET, kernel_cr3);
        write_u64(destination, ENTRY_OFFSET, entry);
        write_u64(destination, STACK_OFFSET, stack_top);
        write_u32(destination, CPU_OFFSET, cpu);
        write_u32(destination, NX_OFFSET, nx as u32);
        write_u32(
            destination,
            FAR_POINTER_OFFSET,
            (page + LONG_OFFSET as u64) as u32,
        );
        write_u16(destination, FAR_POINTER_OFFSET + 4, 0x18);
        write_u32(destination, PAGE_OFFSET, page as u32);
    }
    true
}

unsafe fn blob(start: *const u8, end: *const u8) -> &'static [u8] {
    core::slice::from_raw_parts(start, end as usize - start as usize)
}

unsafe fn install(blob: &[u8], destination: *mut u8, offset: usize, limit: usize) -> bool {
    if blob.len() > limit - offset {
        return false;
    }
    core::ptr::copy_nonoverlapping(blob.as_ptr(), destination.add(offset), blob.len());
    true
}

fn descriptor(base: u32, limit: u32, access: u8, flags: u8) -> u64 {
    let limit = u64::from(limit);
    let base = u64::from(base);
    (limit & 0xFFFF)
        | ((base & 0xFFFF) << 16)
        | (((base >> 16) & 0xFF) << 32)
        | (u64::from(access) << 40)
        | (((limit >> 16) & 0xF) << 48)
        | ((u64::from(flags) & 0xF) << 52)
        | (((base >> 24) & 0xFF) << 56)
}

unsafe fn write_u16(destination: *mut u8, offset: usize, value: u16) {
    core::ptr::write_unaligned(destination.add(offset).cast::<u16>(), value);
}

unsafe fn write_u32(destination: *mut u8, offset: usize, value: u32) {
    core::ptr::write_unaligned(destination.add(offset).cast::<u32>(), value);
}

unsafe fn write_u64(destination: *mut u8, offset: usize, value: u64) {
    core::ptr::write_unaligned(destination.add(offset).cast::<u64>(), value);
}

fn delay_us(microseconds: u64) {
    match timer::tsc_hz() {
        Some(hz) => timer::delay_cycles((u128::from(hz) * u128::from(microseconds) / 1_000_000) as u64),
        None => timer::delay_cycles(microseconds.saturating_mul(2_000)),
    }
}

fn wait_online(index: usize) -> bool {
    let started = timer::read_tsc();
    let budget = timer::tsc_hz().map(|hz| hz.saturating_mul(ONLINE_WAIT_MS) / 1000);
    let mut spins = 0u64;
    loop {
        if SLOTS[index - 1].online.load(Ordering::Acquire) {
            return true;
        }
        match budget {
            Some(limit) => {
                if timer::read_tsc().wrapping_sub(started) > limit {
                    return false;
                }
            }
            None => {
                spins += 1;
                if spins > FALLBACK_SPIN_LIMIT {
                    return false;
                }
            }
        }
        core::hint::spin_loop();
    }
}

#[no_mangle]
pub extern "sysv64" fn ap_entry(cpu_index: u64) -> ! {
    let index = cpu_index as usize;
    if index >= MAX_CPUS {
        halt()
    }
    let Some(selectors) = gdt::init_ap(index) else {
        bootlog::log(&format!(
            "SMP: cpu {} cannot allocate per-CPU tables, halted\n",
            index
        ));
        halt()
    };
    if !idt::load() {
        bootlog::log(&format!(
            "SMP: cpu {} cannot load the IDT, halted\n",
            index
        ));
        halt()
    }
    crate::kernel::cpu::bind_gs(index);
    kpti::initialize_current(index, paging::kernel_cr3());
    if let Err(error) = syscall::init_cpu(index, selectors) {
        bootlog::log(&format!(
            "SMP: cpu {} syscall state failed ({}), halted\n",
            index, error
        ));
        halt()
    }
    if let Err(error) = entry::init_cpu(index) {
        bootlog::log(&format!(
            "SMP: cpu {} entry state failed ({}), halted\n",
            index, error
        ));
        halt()
    }
    if let Err(error) = root_kpti::enable_cpu(index) {
        bootlog::log(&format!(
            "SMP: cpu {} user root failed ({}), halted\n",
            index, error
        ));
        halt()
    }
    let _ = paging::init_cpu_attributes();
    cpu::enable_float();
    kpti::set_fpu_mask(crate::kernel::fpu::mask());
    let _ = cpu::enable_performance();
    let _ = cpu::enable_protections();
    if !apic::prepare_ap() {
        bootlog::log(&format!(
            "SMP: cpu {} local APIC is unavailable, halted\n",
            index
        ));
        halt()
    }
    apic::register_cpu(index);
    if !apic::start_cpu() {
        bootlog::log(&format!(
            "SMP: cpu {} timer is unavailable, halted\n",
            index
        ));
        halt()
    }
    if index >= 1 && index <= MAX_APS {
        SLOTS[index - 1].online.store(true, Ordering::Release);
        AP_COUNT.fetch_add(1, Ordering::Release);
    }
    x86_64::instructions::interrupts::enable();
    crate::kernel::user::sched::run_ap()
}

fn halt() -> ! {
    loop {
        x86_64::instructions::interrupts::disable();
        x86_64::instructions::hlt();
    }
}
