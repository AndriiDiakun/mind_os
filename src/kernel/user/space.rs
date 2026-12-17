use alloc::vec::Vec;

use super::context::UserContext;
use super::layout;
use super::loader;
use super::mem::ProgramMemory;
use crate::kernel::fpu::{self, FpuState};
use crate::kernel::fs::FsContext;
use crate::kernel::interrupts::gdt;
use crate::kernel::memory::paging::layout::PAGE_SIZE;
use crate::kernel::memory::paging::{self, UserTables};
use crate::kernel::memory::FRAME_ALLOCATOR;

pub const EMBEDDED_PROGRAM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/smoke.elf"));
pub const FAULT_PROGRAM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/fault.elf"));
#[allow(dead_code)]
pub const HELLO_PROGRAM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/hello.elf"));
#[allow(dead_code)]
pub const SESSION_PROGRAM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/session.elf"));
pub const INIT_PROGRAM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/init.elf"));
#[allow(dead_code)]
pub const SHELL_PROGRAM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/shell.elf"));

pub struct UserSpace {
    pub context: UserContext,
    pub fpu: FpuState,
    pub fs: FsContext,
    pub image: loader::LoadedImage,
    pub memory: ProgramMemory,
    stack: Vec<StackPage>,
    pub tables: UserTables,
}

impl UserSpace {
    pub fn stack_pages(&self) -> usize {
        self.stack.len()
    }
}

struct StackPage {
    va: u64,
    frame: u64,
    pdpt: u64,
    owned: bool,
    mapped: bool,
}

impl Drop for StackPage {
    fn drop(&mut self) {
        if self.mapped {
            let _ = paging::unmap_user_page(self.pdpt, self.va);
        }
        if self.owned && self.frame != 0 {
            FRAME_ALLOCATOR
                .lock()
                .deallocate_frame(self.frame as *mut u8);
        }
    }
}

pub struct PreparedSpace {
    selectors: gdt::Selectors,
    fs: FsContext,
    image: loader::PreparedImage,
    stack: Vec<StackPage>,
    tables: UserTables,
}

impl PreparedSpace {
    pub fn commit(self) -> Result<UserSpace, loader::LoadError> {
        let PreparedSpace {
            selectors,
            fs,
            image,
            tables,
            mut stack,
        } = self;
        let pdpt = tables.pdpt();
        let loaded = image.commit(pdpt)?;
        for page in &mut stack {
            if !paging::map_user_page(pdpt, page.va, page.frame, true, false) {
                drop(stack);
                return Err(loader::LoadError::MapFailed);
            }
            page.pdpt = pdpt;
            page.mapped = true;
        }
        let space = UserSpace {
            context: UserContext::new(
                loaded.entry,
                layout::STACK_TOP - 8,
                layout::RFLAGS_INIT,
                selectors.user_code.0 as u64,
                selectors.user_data.0 as u64,
            ),
            fpu: fpu::initial(),
            fs,
            image: loaded,
            memory: ProgramMemory::new(pdpt),
            tables,
            stack,
        };
        Ok(space)
    }
}

pub fn build(selectors: gdt::Selectors, bytes: &[u8]) -> Result<UserSpace, loader::LoadError> {
    build_in(selectors, bytes, FsContext::default())
}

pub fn build_in(
    selectors: gdt::Selectors,
    bytes: &[u8],
    fs: FsContext,
) -> Result<UserSpace, loader::LoadError> {
    prepare(selectors, bytes, fs)?.commit()
}

pub fn prepare(
    selectors: gdt::Selectors,
    bytes: &[u8],
    fs: FsContext,
) -> Result<PreparedSpace, loader::LoadError> {
    let image = loader::prepare(bytes)?;
    let tables = UserTables::new().ok_or(loader::LoadError::OutOfMemory)?;
    let mut stack = Vec::new();
    for index in 0..layout::STACK_PAGES {
        let frame = FRAME_ALLOCATOR
            .lock()
            .allocate_zeroed_frame()
            .ok_or(loader::LoadError::OutOfMemory)?;
        let va = layout::STACK_BOTTOM + index as u64 * PAGE_SIZE;
        stack.push(StackPage {
            va,
            frame: frame as u64,
            pdpt: 0,
            owned: true,
            mapped: false,
        });
    }
    Ok(PreparedSpace {
        selectors,
        fs,
        image,
        stack,
        tables,
    })
}
