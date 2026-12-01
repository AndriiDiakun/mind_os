use super::apic;
use crate::kernel::utils::sync::SpinMutex;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU8, Ordering};
use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame};

pub type Handler = extern "x86-interrupt" fn(InterruptStackFrame);

pub const CLASS_TIMER: u8 = 0x20;
#[allow(dead_code)]
pub const CLASS_DEVICE: u8 = 0x40;
#[allow(dead_code)]
pub const CLASS_LOW: u8 = 0x60;

const FIRST_VECTOR: usize = 0x20;
const LAST_VECTOR: usize = 0xFF;
const VECTORS: usize = LAST_VECTOR - FIRST_VECTOR + 1;

struct Entry {
    name: &'static str,
    #[allow(dead_code)]
    class: u8,
    handler: Handler,
}

static TABLE: SpinMutex<[Option<Entry>; VECTORS]> = SpinMutex::new([const { None }; VECTORS]);
static TPR: AtomicU8 = AtomicU8::new(0);

pub fn register(vector: usize, name: &'static str, handler: Handler) -> bool {
    if !(FIRST_VECTOR..=LAST_VECTOR).contains(&vector) {
        return false;
    }
    let index = vector - FIRST_VECTOR;
    let mut table = TABLE.lock();
    if table[index].is_some() {
        return false;
    }
    table[index] = Some(Entry {
        name,
        class: class_of(vector),
        handler,
    });
    true
}

pub fn class_of(vector: usize) -> u8 {
    (vector as u8) & 0xF0
}

pub fn handler_of(vector: usize) -> Option<Handler> {
    let index = vector.checked_sub(FIRST_VECTOR).filter(|i| *i < VECTORS)?;
    TABLE.lock()[index].as_ref().map(|entry| entry.handler)
}

pub fn registered() -> Vec<&'static str> {
    TABLE
        .lock()
        .iter()
        .flatten()
        .map(|entry| entry.name)
        .collect()
}

pub fn wire(table: &mut InterruptDescriptorTable) {
    let guard = TABLE.lock();
    for (index, slot) in guard.iter().enumerate() {
        if let Some(entry) = slot {
            table[index + FIRST_VECTOR].set_handler_fn(entry.handler);
        }
    }
}

pub struct PriorityGuard(u8);

pub fn enter(class: u8) -> PriorityGuard {
    let previous = TPR.swap(class, Ordering::Relaxed);
    apic::write_task_priority(class);
    PriorityGuard(previous)
}

impl Drop for PriorityGuard {
    fn drop(&mut self) {
        TPR.store(self.0, Ordering::Relaxed);
        apic::write_task_priority(self.0);
    }
}
