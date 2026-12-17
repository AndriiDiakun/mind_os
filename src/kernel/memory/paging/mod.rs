pub mod kpti;
pub mod layout;
pub mod map;
pub mod report;
pub mod table;
pub mod user;

pub use user::UserTables;

use alloc::format;
use core::arch::x86_64::__cpuid;
use x86_64::instructions::tlb;
use x86_64::registers::control::{Cr3, Cr3Flags};
use x86_64::registers::model_specific::{Efer, EferFlags, Msr};
use x86_64::structures::paging::PhysFrame;
use x86_64::{PhysAddr, VirtAddr};

use crate::kernel::cpu::{self, MAX_CPUS};
use crate::kernel::memory::frame::FrameStats;
use crate::kernel::memory::{PhysicalMemoryRegion, FRAME_ALLOCATOR};
use crate::kernel::utils::bootlog;
use crate::kernel::utils::sync::SpinMutex;
use map::Mapper;

pub struct PagingSnapshot {
    pub active: bool,
    pub cr3: u64,
    pub user_cr3: u64,
    pub kpti: bool,
    pub identity_end: u64,
    pub extra_pages: u64,
    pub nx: bool,
    pub exec_regions: usize,
    pub mmio_regions: usize,
    pub frames: FrameStats,
}

#[derive(Clone, Copy)]
pub struct KptiRange {
    pub start: u64,
    pub len: u64,
    pub writable: bool,
    pub executable: bool,
}

struct PagingState {
    mapper: Option<Mapper>,
    kpti_data: u64,
}

impl PagingState {
    const fn empty() -> Self {
        Self {
            mapper: None,
            kpti_data: 0,
        }
    }
}

static PAGING: SpinMutex<PagingState> = SpinMutex::new(PagingState::empty());

const IA32_PAT: u32 = 0x277;
const PAT_ENTRY_ONE_MASK: u64 = 0b111 << 8;
const PAT_ENTRY_ONE_WC: u64 = 0b001 << 8;

fn enable_write_combining() -> bool {
    let supported = __cpuid(1).edx & (1 << 16) != 0;
    if !supported {
        return false;
    }
    let pat = unsafe { Msr::new(IA32_PAT).read() };
    let updated = (pat & !PAT_ENTRY_ONE_MASK) | PAT_ENTRY_ONE_WC;
    unsafe {
        Msr::new(IA32_PAT).write(updated);
    }
    true
}

pub fn init_cpu_attributes() -> bool {
    enable_write_combining()
}

pub fn init(
    phys_top: u64,
    exec_regions: &[PhysicalMemoryRegion],
    mmio_regions: &[PhysicalMemoryRegion],
    framebuffer_base: u64,
    framebuffer_size: u64,
    acpi_rsdp: u64,
) -> Result<(), &'static str> {
    let nx = nx_supported();
    let write_combining = init_cpu_attributes();
    let mut mapper = Mapper::build(phys_top, exec_regions, mmio_regions, nx)
        .ok_or("paging: no frames available for page tables")?;

    if framebuffer_size > 0 {
        let mapped = if write_combining {
            mapper.ensure_write_combining_range(framebuffer_base, framebuffer_size)
        } else {
            mapper.ensure_device_range(framebuffer_base, framebuffer_size)
        };
        if !mapped {
            return Err("paging: cannot map the framebuffer");
        }
        bootlog::log(&format!(
            "PAGING: framebuffer {:#x} {} KiB mapped {}\n",
            framebuffer_base,
            framebuffer_size / 1024,
            if write_combining {
                "write-combining"
            } else {
                "uncached"
            }
        ));
    }
    if acpi_rsdp != 0 && !mapper.ensure_range(acpi_rsdp, layout::PAGE_SIZE) {
        return Err("paging: cannot map the ACPI root table");
    }

    let kpti_frames = FRAME_ALLOCATOR
        .lock()
        .allocate_contiguous_frames(MAX_CPUS)
        .ok_or("paging: no frames available for the KPTI scratch pages")?;
    let kpti_data = kpti_frames as u64;
    unsafe {
        core::ptr::write_bytes(
            kpti_frames,
            0,
            MAX_CPUS * layout::PAGE_SIZE as usize,
        );
    }
    for index in 0..MAX_CPUS {
        let va = layout::KPTI_DATA_VA + index as u64 * layout::PAGE_SIZE;
        let frame = kpti_data + index as u64 * layout::PAGE_SIZE;
        if !mapper.map_kernel_page(va, frame, true, false) {
            return Err("paging: cannot map the KPTI scratch pages");
        }
    }

    if nx {
        unsafe {
            Efer::update(|flags| flags.insert(EferFlags::NO_EXECUTE_ENABLE));
        }
    }
    install_cr3(mapper.pml4().phys());
    kpti::initialize(mapper.pml4().phys());
    let _ = mapper.take_changed_range();

    let mut state = PAGING.lock();
    state.mapper = Some(mapper);
    state.kpti_data = kpti_data;
    Ok(())
}

pub fn kernel_cr3() -> u64 {
    PAGING
        .lock()
        .mapper
        .as_ref()
        .map_or(0, |mapper| mapper.pml4().phys())
}

pub fn init_cpu_root(index: usize, ranges: &[KptiRange]) -> Option<u64> {
    let mut state = PAGING.lock();
    let kpti_data = state.kpti_data;
    let mapper = state.mapper.as_mut()?;
    let user = mapper.build_user_root(index, ranges, kpti_data)?;
    let cr3 = user.phys();
    kpti::set_user_root(cr3);
    Some(cr3)
}

pub fn ensure_device_range(addr: u64, len: u64) -> bool {
    let mut state = PAGING.lock();
    let Some(mapper) = state.mapper.as_mut() else {
        return false;
    };
    let mapped = mapper.ensure_device_range(addr, len);
    if let Some((start, end, reason)) = mapper.take_changed_range() {
        bootlog::log(&format!(
            "PAGING: remap {:#x}..{:#x} reason {} invalidated\n",
            start, end, reason
        ));
        flush_range(start, end);
    }
    mapped
}

pub fn ensure_executable_page(va: u64) -> bool {
    let mut state = PAGING.lock();
    let Some(mapper) = state.mapper.as_mut() else {
        return false;
    };
    let done = mapper.make_executable(va);
    if let Some((start, end, reason)) = mapper.take_changed_range() {
        bootlog::log(&format!(
            "PAGING: remap {:#x}..{:#x} reason {} invalidated\n",
            start, end, reason
        ));
        flush_range(start, end);
    }
    done
}

pub struct UserSwitch {
    cpu: usize,
    previous: u64,
    kernel_previous: u64,
    kernel: bool,
}

impl Drop for UserSwitch {
    fn drop(&mut self) {
        let mut state = PAGING.lock();
        if let Some(mapper) = state.mapper.as_mut() {
            mapper.set_user_entry(self.cpu, self.previous);
            if self.kernel {
                mapper.set_kernel_user_entry(self.kernel_previous);
            }
        }
        if self.kernel {
            reload_cr3();
        }
    }
}

pub fn use_user(pdpt: u64) -> UserSwitch {
    let installed = if pdpt == 0 {
        0
    } else {
        pdpt | layout::flags::PRESENT | layout::flags::WRITABLE | layout::flags::USER
    };
    let cpu = cpu::current();
    let kpti = kpti::active();
    let (previous, kernel_previous) = {
        let mut state = PAGING.lock();
        match state.mapper.as_mut() {
            Some(mapper) => {
                let previous = mapper.set_user_entry(cpu, installed);
                let kernel_previous = if kpti {
                    0
                } else {
                    mapper.set_kernel_user_entry(installed)
                };
                (previous, kernel_previous)
            }
            None => (0, 0),
        }
    };
    if !kpti {
        reload_cr3();
    }
    UserSwitch {
        cpu,
        previous,
        kernel_previous,
        kernel: !kpti,
    }
}

fn reload_cr3() {
    unsafe {
        let (frame, flags) = Cr3::read();
        Cr3::write(frame, flags);
    }
}

pub fn map_user_page(pdpt: u64, va: u64, frame: u64, writable: bool, executable: bool) -> bool {
    let mut state = PAGING.lock();
    let Some(mapper) = state.mapper.as_mut() else {
        return false;
    };
    let mapped = mapper.map_user_page(pdpt, va, frame, writable, executable);
    if let Some((start, end, _)) = mapper.take_changed_range() {
        flush_range(start, end);
    }
    mapped
}

pub fn translate_user(pdpt: u64, va: u64, write: bool) -> Option<u64> {
    let state = PAGING.lock();
    state.mapper.as_ref()?.translate_user(pdpt, va, write)
}

pub fn map_user_large_page(
    pdpt: u64,
    va: u64,
    block: u64,
    writable: bool,
    executable: bool,
) -> bool {
    let mut state = PAGING.lock();
    let Some(mapper) = state.mapper.as_mut() else {
        return false;
    };
    let mapped = mapper.map_user_large_page(pdpt, va, block, writable, executable);
    if let Some((start, end, _)) = mapper.take_changed_range() {
        flush_range(start, end);
    }
    mapped
}

pub fn unmap_user_large_page(pdpt: u64, va: u64) -> Option<u64> {
    let mut state = PAGING.lock();
    let mapper = state.mapper.as_mut()?;
    let block = mapper.unmap_user_large_page(pdpt, va)?;
    if let Some((start, end, _)) = mapper.take_changed_range() {
        flush_range(start, end);
    }
    Some(block)
}

pub fn unmap_user_page(pdpt: u64, va: u64) -> Option<u64> {
    let mut state = PAGING.lock();
    let mapper = state.mapper.as_mut()?;
    let frame = mapper.unmap_user_page(pdpt, va)?;
    if let Some((start, end, _)) = mapper.take_changed_range() {
        flush_range(start, end);
    }
    Some(frame)
}

fn flush_range(start: u64, end: u64) {
    let mut page = layout::align_down(start, layout::PAGE_SIZE);
    while page < end {
        tlb::flush(VirtAddr::new(page));
        let next = page.saturating_add(layout::PAGE_SIZE);
        if next <= page {
            break;
        }
        page = next;
    }
}

pub fn snapshot() -> PagingSnapshot {
    let state = PAGING.lock();
    let frames = FRAME_ALLOCATOR.lock().stats();
    match state.mapper.as_ref() {
        Some(mapper) => PagingSnapshot {
            active: true,
            cr3: mapper.pml4().phys(),
            user_cr3: kpti::user_cr3(),
            kpti: kpti::active(),
            identity_end: mapper.identity_end(),
            extra_pages: mapper.extra_pages(),
            nx: mapper.nx(),
            exec_regions: mapper.exec_count(),
            mmio_regions: mapper.mmio_count(),
            frames,
        },
        None => PagingSnapshot {
            active: false,
            cr3: 0,
            user_cr3: 0,
            kpti: false,
            identity_end: 0,
            extra_pages: 0,
            nx: false,
            exec_regions: 0,
            mmio_regions: 0,
            frames,
        },
    }
}

pub fn log_state() {
    let snapshot = snapshot();
    if !snapshot.active {
        bootlog::log("PAGING: inactive, firmware page tables still in use\n");
        return;
    }
    bootlog::log(&format!(
        "PAGING: own 4-level tables, CR3 {:#x}, identity 0..{} MiB, user base {:#x} reserved, NX {}, MMIO {} region(s), extra {} page(s), frames {} of {} allocated, KPTI {} user CR3 {:#x}\n",
        snapshot.cr3,
        snapshot.identity_end / (1024 * 1024),
        layout::USER_VA_BASE,
        snapshot.nx as u8,
        snapshot.mmio_regions,
        snapshot.extra_pages,
        snapshot.frames.allocated,
        snapshot.frames.total,
        if snapshot.kpti { "on" } else { "off" },
        snapshot.user_cr3
    ));
}

fn install_cr3(pml4: u64) {
    unsafe {
        Cr3::write(
            PhysFrame::containing_address(PhysAddr::new(pml4)),
            Cr3Flags::empty(),
        );
    }
}

fn nx_supported() -> bool {
    let ext = __cpuid(0x8000_0000);
    if ext.eax < 0x8000_0001 {
        return false;
    }
    let features = __cpuid(0x8000_0001);
    features.edx & (1 << 20) != 0
}
