pub const MIN_OFFSET: u8 = 0x40;
pub const MAX_OFFSET: u8 = 0xFC;

pub fn next_offset(raw: u8, visited: &mut u64) -> Option<u8> {
    let offset = raw & 0xFC;
    if !(MIN_OFFSET..=MAX_OFFSET).contains(&offset) {
        return None;
    }
    let bit = 1u64 << ((offset - MIN_OFFSET) >> 2);
    if *visited & bit != 0 {
        return None;
    }
    *visited |= bit;
    Some(offset)
}

#[cfg(test)]
mod tests {
    use super::next_offset;

    #[test]
    fn rejects_reserved_and_unaligned_offsets() {
        let mut visited = 0;
        assert_eq!(next_offset(0x00, &mut visited), None);
        assert_eq!(next_offset(0x3C, &mut visited), None);
        assert_eq!(next_offset(0x01, &mut visited), None);
    }

    #[test]
    fn accepts_aligned_offsets_and_masks_low_bits() {
        let mut visited = 0;
        assert_eq!(next_offset(0x40, &mut visited), Some(0x40));
        assert_eq!(next_offset(0xFF, &mut visited), Some(0xFC));
    }

    #[test]
    fn stops_on_repeated_offsets() {
        let mut visited = 0;
        assert_eq!(next_offset(0x40, &mut visited), Some(0x40));
        assert_eq!(next_offset(0x40, &mut visited), None);
        assert_eq!(next_offset(0xFC, &mut visited), Some(0xFC));
        assert_eq!(next_offset(0xFC, &mut visited), None);
    }
}
