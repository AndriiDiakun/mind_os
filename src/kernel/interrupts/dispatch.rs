use super::apic;
use crate::kernel::cpu::{self, MAX_CPUS};
use crate::kernel::utils::sync::SpinMutex;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU8, Ordering};
use x86_64::structures::idt::{Entry, HandlerFunc, InterruptDescriptorTable, InterruptStackFrame};
use x86_64::VirtAddr;

pub type Handler = extern "x86-interrupt" fn(InterruptStackFrame);

pub const CLASS_TIMER: u8 = 0x20;
#[allow(dead_code)]
pub const CLASS_DEVICE: u8 = 0x40;
#[allow(dead_code)]
pub const CLASS_LOW: u8 = 0x60;

const FIRST_VECTOR: usize = 0x20;
const LAST_VECTOR: usize = 0xFF;
const VECTORS: usize = LAST_VECTOR - FIRST_VECTOR + 1;

enum Target {
    Interrupt(Handler),
    Address(u64),
}

impl Target {
    fn apply(&self, entry: &mut Entry<HandlerFunc>) {
        match self {
            Self::Interrupt(handler) => {
                entry.set_handler_fn(*handler);
            }
            Self::Address(address) => unsafe {
                entry.set_handler_addr(VirtAddr::new(*address));
            },
        }
    }
}

struct Slot {
    name: &'static str,
    target: Target,
}

static TABLE: SpinMutex<[Option<Slot>; VECTORS]> = SpinMutex::new([const { None }; VECTORS]);
static TPR: [AtomicU8; MAX_CPUS] = [const { AtomicU8::new(0) }; MAX_CPUS];

fn insert(vector: usize, slot: Slot) -> bool {
    if !(FIRST_VECTOR..=LAST_VECTOR).contains(&vector) {
        return false;
    }
    let index = vector - FIRST_VECTOR;
    let mut table = TABLE.lock();
    if table[index].is_some() {
        return false;
    }
    table[index] = Some(slot);
    true
}

pub fn register(vector: usize, name: &'static str, handler: Handler) -> bool {
    insert(
        vector,
        Slot {
            name,
            target: Target::Interrupt(handler),
        },
    )
}

pub fn register_address(vector: usize, name: &'static str, address: u64) -> bool {
    insert(
        vector,
        Slot {
            name,
            target: Target::Address(address),
        },
    )
}

pub fn registered() -> Vec<&'static str> {
    TABLE
        .lock()
        .iter()
        .flatten()
        .map(|slot| slot.name)
        .collect()
}

pub fn wire(table: &mut InterruptDescriptorTable) {
    let guard = TABLE.lock();
    for (index, slot) in guard.iter().enumerate() {
        if let Some(slot) = slot {
            slot.target.apply(&mut table[index + FIRST_VECTOR]);
        }
    }
}

pub fn apply(vector: usize, table: &mut InterruptDescriptorTable) {
    let Some(index) = vector
        .checked_sub(FIRST_VECTOR)
        .filter(|index| *index < VECTORS)
    else {
        return;
    };
    if let Some(slot) = TABLE.lock()[index].as_ref() {
        slot.target.apply(&mut table[vector]);
    }
}

pub struct PriorityGuard {
    index: usize,
    previous: u8,
}

pub fn enter(class: u8) -> PriorityGuard {
    let index = cpu::current();
    let previous = TPR[index].swap(class, Ordering::Relaxed);
    apic::write_task_priority(class);
    PriorityGuard { index, previous }
}

impl Drop for PriorityGuard {
    fn drop(&mut self) {
        TPR[self.index].store(self.previous, Ordering::Relaxed);
        apic::write_task_priority(self.previous);
    }
}
