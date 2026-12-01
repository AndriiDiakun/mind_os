extern crate alloc;

use alloc::vec::Vec;

pub struct AddressPool {
    used: u128,
    limit: u8,
}

impl AddressPool {
    pub const fn new(limit: u8) -> Self {
        Self {
            used: 0,
            limit: if limit > 127 { 127 } else { limit },
        }
    }

    pub fn allocate(&mut self) -> Option<u8> {
        let mut address = 1u8;
        while address <= self.limit {
            let bit = 1u128 << address;
            if self.used & bit == 0 {
                self.used |= bit;
                return Some(address);
            }
            address += 1;
        }
        None
    }

    pub fn release(&mut self, address: u8) {
        if address != 0 && address <= self.limit {
            self.used &= !(1u128 << address);
        }
    }
}

pub fn open_slot<T>(
    slots: &mut Vec<T>,
    limit: usize,
    free: impl Fn(&T) -> bool,
    value: T,
) -> Option<u8> {
    if let Some(index) = slots.iter().position(free) {
        slots[index] = value;
        return Some(index as u8);
    }
    if slots.len() >= limit {
        return None;
    }
    slots.push(value);
    Some((slots.len() - 1) as u8)
}

#[cfg(test)]
mod tests {
    use super::{open_slot, AddressPool};

    #[test]
    fn allocates_lowest_free_address() {
        let mut pool = AddressPool::new(127);
        assert_eq!(pool.allocate(), Some(1));
        assert_eq!(pool.allocate(), Some(2));
        assert_eq!(pool.allocate(), Some(3));
        pool.release(1);
        assert_eq!(pool.allocate(), Some(1));
        assert_eq!(pool.allocate(), Some(4));
    }

    #[test]
    fn release_ignores_reserved_and_out_of_range() {
        let mut pool = AddressPool::new(4);
        assert_eq!(pool.allocate(), Some(1));
        pool.release(0);
        pool.release(5);
        assert_eq!(pool.allocate(), Some(2));
    }

    #[test]
    fn exhaustion_and_reuse() {
        let mut pool = AddressPool::new(2);
        assert_eq!(pool.allocate(), Some(1));
        assert_eq!(pool.allocate(), Some(2));
        assert_eq!(pool.allocate(), None);
        pool.release(2);
        assert_eq!(pool.allocate(), Some(2));
        assert_eq!(pool.allocate(), None);
    }

    #[test]
    fn slots_reuse_inactive_and_keep_indices() {
        let mut slots: alloc::vec::Vec<u8> = alloc::vec![7, 0, 8];
        assert_eq!(open_slot(&mut slots, 3, |value| *value == 0, 9), Some(1));
        assert_eq!(slots, alloc::vec![7, 9, 8]);
        assert_eq!(open_slot(&mut slots, 3, |value| *value == 0, 5), None);
        slots[0] = 0;
        assert_eq!(open_slot(&mut slots, 3, |value| *value == 0, 6), Some(0));
    }
}
