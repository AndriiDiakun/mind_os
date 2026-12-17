use super::abi::{user_range, EFAULT};
use super::audit;
use crate::kernel::memory::paging;
use crate::kernel::memory::paging::layout::page_chunk;

pub fn validate_user(pointer: u64, len: usize, write: bool) -> Result<(), u64> {
    visit(pointer, len, write, |_, _| {})
}

pub fn is_user_mapped(pointer: u64) -> bool {
    super::mem::with(|memory| paging::translate_user(memory.pdpt(), pointer, false))
        .flatten()
        .is_some()
}

pub fn read_user(pointer: u64, out: &mut [u8]) -> Result<(), u64> {
    let mut done = 0usize;
    visit(pointer, out.len(), false, |physical, chunk| {
        unsafe {
            core::ptr::copy_nonoverlapping(
                physical as *const u8,
                out.as_mut_ptr().add(done),
                chunk,
            );
        }
        done += chunk;
    })
}

pub fn write_user(pointer: u64, data: &[u8]) -> Result<(), u64> {
    let mut done = 0usize;
    visit(pointer, data.len(), true, |physical, chunk| {
        unsafe {
            core::ptr::copy_nonoverlapping(
                data.as_ptr().add(done),
                physical as *mut u8,
                chunk,
            );
        }
        done += chunk;
    })
}

pub fn write_user_readonly(pointer: u64, data: &[u8]) -> Result<(), u64> {
    let mut done = 0usize;
    visit(pointer, data.len(), false, |physical, chunk| {
        unsafe {
            core::ptr::copy_nonoverlapping(
                data.as_ptr().add(done),
                physical as *mut u8,
                chunk,
            );
        }
        done += chunk;
    })
}

fn visit(
    pointer: u64,
    len: usize,
    write: bool,
    mut copy: impl FnMut(u64, usize),
) -> Result<(), u64> {
    if len == 0 {
        return Ok(());
    }
    if !user_range(pointer, len as u64) {
        return Err(reject(pointer, len as u64, write, "outside window"));
    }
    let end = pointer + len as u64;
    let mut address = pointer;
    while address < end {
        let chunk = page_chunk(address, end);
        let physical = match super::mem::with(|memory| {
            paging::translate_user(memory.pdpt(), address, write)
        }) {
            Some(Some(physical)) => physical,
            _ => return Err(reject(address, end - address, write, "not mapped")),
        };
        copy(physical, chunk);
        address += chunk as u64;
    }
    Ok(())
}

fn reject(address: u64, len: u64, write: bool, reason: &'static str) -> u64 {
    audit::fault(address, len, write, reason);
    EFAULT
}
