pub const HEADER_BYTES: usize = 36;
pub const MAX_TABLE_BYTES: usize = 1 << 22;

pub fn bounded_length(raw: u32, minimum: usize) -> Option<usize> {
    let length = raw as usize;
    if length >= minimum && length <= MAX_TABLE_BYTES {
        Some(length)
    } else {
        None
    }
}

pub fn entry_end(offset: usize, entry_len: usize, table_len: usize) -> Option<usize> {
    let end = offset.checked_add(entry_len)?;
    if end <= table_len {
        Some(end)
    } else {
        None
    }
}

pub fn valid_entry_address(address: u64, length: usize) -> bool {
    address != 0
        && length >= HEADER_BYTES
        && address.checked_add(length as u64).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_lengths_outside_the_safe_window() {
        assert_eq!(bounded_length(0, HEADER_BYTES), None);
        assert_eq!(bounded_length(35, HEADER_BYTES), None);
        assert_eq!(bounded_length(36, HEADER_BYTES), Some(36));
        assert_eq!(bounded_length(MAX_TABLE_BYTES as u32, HEADER_BYTES), Some(MAX_TABLE_BYTES));
        assert_eq!(bounded_length(MAX_TABLE_BYTES as u32 + 1, HEADER_BYTES), None);
        assert_eq!(bounded_length(u32::MAX, HEADER_BYTES), None);
    }

    #[test]
    fn rejects_entry_overflow_and_truncation() {
        assert_eq!(entry_end(10, 2, 20), Some(12));
        assert_eq!(entry_end(10, 11, 20), None);
        assert_eq!(entry_end(usize::MAX, 2, 100), None);
        assert_eq!(entry_end(0, 0, 0), Some(0));
    }

    #[test]
    fn rejects_invalid_entry_addresses() {
        assert!(!valid_entry_address(0, HEADER_BYTES));
        assert!(!valid_entry_address(0x1000, HEADER_BYTES - 1));
        assert!(!valid_entry_address(u64::MAX - 8, HEADER_BYTES));
        assert!(valid_entry_address(0x1000, HEADER_BYTES));
    }
}
