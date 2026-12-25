pub fn valid_lba_range(start_lba: u32, count: u32, sectors: u32) -> bool {
    let end = start_lba as u64 + count as u64;
    end <= sectors as u64
}

pub fn sector_buffer_bytes(count: u32, sector_size: usize) -> Option<usize> {
    (count as usize).checked_mul(sector_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_ranges_inside_the_device() {
        assert!(valid_lba_range(0, 1, 1));
        assert!(valid_lba_range(0, 4096, 4096));
        assert!(valid_lba_range(4095, 1, 4096));
        assert!(valid_lba_range(4096, 0, 4096));
    }

    #[test]
    fn rejects_wrapping_and_past_end_ranges() {
        assert!(!valid_lba_range(4096, 1, 4096));
        assert!(!valid_lba_range(4095, 2, 4096));
        assert!(!valid_lba_range(u32::MAX, 1, u32::MAX));
        assert!(!valid_lba_range(u32::MAX - 1, 4, u32::MAX));
        assert!(!valid_lba_range(0, 1, 0));
    }

    #[test]
    fn buffer_size_uses_checked_multiplication() {
        assert_eq!(sector_buffer_bytes(0, 512), Some(0));
        assert_eq!(sector_buffer_bytes(2, 512), Some(1024));
        assert_eq!(sector_buffer_bytes(u32::MAX, 512), (u32::MAX as usize).checked_mul(512));
    }
}
