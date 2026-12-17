pub const FADT_LEGACY_LENGTH: usize = 44;
pub const FADT_EXTENDED_LENGTH: usize = 148;
const LEGACY_DSDT_OFFSET: usize = 40;
const EXTENDED_DSDT_OFFSET: usize = 140;
const PM1A_CNT_BLK_OFFSET: usize = 64;
const PM1B_CNT_BLK_OFFSET: usize = 68;
const PM1_CNT_LEN_OFFSET: usize = 89;

pub fn pm1a_cnt_block(fadt: &[u8]) -> Option<u16> {
    pm1_cnt_block(fadt, PM1A_CNT_BLK_OFFSET)
}

pub fn pm1b_cnt_block(fadt: &[u8]) -> Option<u16> {
    pm1_cnt_block(fadt, PM1B_CNT_BLK_OFFSET)
}

fn pm1_cnt_block(fadt: &[u8], offset: usize) -> Option<u16> {
    if fadt.len() <= PM1_CNT_LEN_OFFSET || fadt[PM1_CNT_LEN_OFFSET] < 2 {
        return None;
    }
    let bytes: [u8; 4] = fadt.get(offset..offset + 4)?.try_into().ok()?;
    let address = u32::from_le_bytes(bytes);
    if address == 0 || address > u16::MAX as u32 {
        None
    } else {
        Some(address as u16)
    }
}

pub fn dsdt_address(fadt: &[u8]) -> Option<u64> {
    if fadt.len() < FADT_LEGACY_LENGTH {
        return None;
    }
    if fadt.len() >= FADT_EXTENDED_LENGTH {
        let extended = u64::from_le_bytes(
            fadt[EXTENDED_DSDT_OFFSET..EXTENDED_DSDT_OFFSET + 8]
                .try_into()
                .ok()?,
        );
        if extended != 0 {
            return Some(extended);
        }
    }
    let legacy = u32::from_le_bytes(
        fadt[LEGACY_DSDT_OFFSET..FADT_LEGACY_LENGTH]
            .try_into()
            .ok()?,
    );
    if legacy == 0 {
        None
    } else {
        Some(u64::from(legacy))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fadt(len: usize, legacy: u32, extended: u64) -> Vec<u8> {
        let mut bytes = vec![0u8; len];
        if len >= FADT_LEGACY_LENGTH {
            bytes[LEGACY_DSDT_OFFSET..FADT_LEGACY_LENGTH]
                .copy_from_slice(&legacy.to_le_bytes());
        }
        if len >= FADT_EXTENDED_LENGTH {
            bytes[EXTENDED_DSDT_OFFSET..EXTENDED_DSDT_OFFSET + 8]
                .copy_from_slice(&extended.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn reads_legacy_pointer() {
        let bytes = fadt(FADT_LEGACY_LENGTH, 0x1234_5678, 0);
        assert_eq!(dsdt_address(&bytes), Some(0x1234_5678));
    }

    #[test]
    fn prefers_extended_pointer() {
        let bytes = fadt(FADT_EXTENDED_LENGTH, 0x1234_5678, 0x1_2345_6789);
        assert_eq!(dsdt_address(&bytes), Some(0x1_2345_6789));
    }

    #[test]
    fn falls_back_when_extended_is_zero() {
        let bytes = fadt(FADT_EXTENDED_LENGTH, 0x0ABC_DEF0, 0);
        assert_eq!(dsdt_address(&bytes), Some(0x0ABC_DEF0));
    }

    #[test]
    fn rejects_short_table() {
        let bytes = fadt(FADT_LEGACY_LENGTH - 1, 0x1234_5678, 0);
        assert!(dsdt_address(&bytes).is_none());
    }

    #[test]
    fn rejects_zero_pointer() {
        let bytes = fadt(FADT_EXTENDED_LENGTH, 0, 0);
        assert!(dsdt_address(&bytes).is_none());
    }

    #[test]
    fn reads_pm1_control_blocks() {
        let mut bytes = vec![0u8; 92];
        bytes[PM1A_CNT_BLK_OFFSET..PM1A_CNT_BLK_OFFSET + 4].copy_from_slice(&0x0604u32.to_le_bytes());
        bytes[PM1B_CNT_BLK_OFFSET..PM1B_CNT_BLK_OFFSET + 4].copy_from_slice(&0x0000u32.to_le_bytes());
        assert!(pm1a_cnt_block(&bytes).is_none());
        bytes[PM1_CNT_LEN_OFFSET] = 2;
        assert_eq!(pm1a_cnt_block(&bytes), Some(0x0604));
        assert_eq!(pm1b_cnt_block(&bytes), None);
    }
}
