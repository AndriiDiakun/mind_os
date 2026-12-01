use core::cell::Cell;
use core::ptr::read_volatile;
use super::regs::{CompletionEntry, SubmissionEntry};

pub struct QueuePair {
    sq: *mut SubmissionEntry,
    cq: *const CompletionEntry,
    size: u32,
    tail: Cell<u32>,
    head: Cell<u32>,
    phase: Cell<u8>,
}

impl QueuePair {
    pub fn new(sq: *mut SubmissionEntry, cq: *const CompletionEntry, size: u32) -> Self {
        Self {
            sq,
            cq,
            size,
            tail: Cell::new(0),
            head: Cell::new(0),
            phase: Cell::new(1),
        }
    }

    pub fn tail(&self) -> u32 {
        self.tail.get()
    }

    pub fn head(&self) -> u32 {
        self.head.get()
    }

    pub fn push(&self, entry: &SubmissionEntry) {
        let index = self.tail.get() as usize;
        unsafe {
            let target = self.sq.add(index);
            for (slot, word) in entry.0.iter().enumerate() {
                core::ptr::write_volatile(&mut (*target).0[slot], *word);
            }
        }
        self.tail.set((index as u32 + 1) % self.size);
    }

    pub fn pop(&self) -> Option<CompletionEntry> {
        let index = self.head.get() as usize;
        let entry = unsafe { CompletionEntry(read_volatile(&(*self.cq.add(index)).0)) };
        if entry.phase() != self.phase.get() {
            return None;
        }
        let next = (index as u32 + 1) % self.size;
        self.head.set(next);
        if next == 0 {
            self.phase.set(self.phase.get() ^ 1);
        }
        Some(entry)
    }
}
