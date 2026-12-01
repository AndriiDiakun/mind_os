use alloc::string::String;

pub const IDENTIFY_WORDS: usize = 256;
const MODEL_WORD: usize = 27;
const MODEL_WORDS: usize = 20;
const LBA28_WORD: usize = 60;
const SUPPORTED_WORD: usize = 83;
const ENABLED_WORD: usize = 86;
const LBA48_WORD: usize = 100;
const LBA48_FLAG: u16 = 1 << 10;
const FALLBACK_SECTORS: u32 = 2048;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct IdentifyInfo {
    pub model: String,
    pub sectors: u32,
    pub lba48: bool,
}

pub fn parse(words: &[u16]) -> Option<IdentifyInfo> {
    if words.len() < IDENTIFY_WORDS {
        return None;
    }
    let lba48_sectors = (words[LBA48_WORD] as u64)
        | ((words[LBA48_WORD + 1] as u64) << 16)
        | ((words[LBA48_WORD + 2] as u64) << 32)
        | ((words[LBA48_WORD + 3] as u64) << 48);
    let lba48 = words[SUPPORTED_WORD] & LBA48_FLAG != 0
        && words[ENABLED_WORD] & LBA48_FLAG != 0
        && lba48_sectors > 0;
    let lba28_sectors = (words[LBA28_WORD] as u32) | ((words[LBA28_WORD + 1] as u32) << 16);
    let raw = if lba48 {
        lba48_sectors.min(u32::MAX as u64) as u32
    } else {
        lba28_sectors
    };
    Some(IdentifyInfo {
        model: model(words),
        sectors: if raw == 0 { FALLBACK_SECTORS } else { raw },
        lba48,
    })
}

pub fn model(words: &[u16]) -> String {
    if words.len() < MODEL_WORD + MODEL_WORDS {
        return String::new();
    }
    let mut bytes = [0u8; MODEL_WORDS * 2];
    for (index, word) in words[MODEL_WORD..MODEL_WORD + MODEL_WORDS].iter().enumerate() {
        bytes[index * 2] = (word >> 8) as u8;
        bytes[index * 2 + 1] = *word as u8;
    }
    let text = String::from_utf8_lossy(&bytes);
    let cleaned: String = text.chars().filter(|ch| !ch.is_control()).collect();
    String::from(cleaned.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words_with(model: &str) -> [u16; IDENTIFY_WORDS] {
        let mut words = [0u16; IDENTIFY_WORDS];
        let mut chars = model.as_bytes().iter().copied().chain(core::iter::repeat(b' '));
        for slot in words[MODEL_WORD..MODEL_WORD + MODEL_WORDS].iter_mut() {
            let high = chars.next().unwrap_or(b' ');
            let low = chars.next().unwrap_or(b' ');
            *slot = ((high as u16) << 8) | low as u16;
        }
        words
    }

    #[test]
    fn prefers_lba48_capacity() {
        let mut words = words_with("Samsung SSD");
        words[LBA28_WORD] = 0xFFFF;
        words[LBA28_WORD + 1] = 0x0FFF;
        words[SUPPORTED_WORD] = LBA48_FLAG;
        words[ENABLED_WORD] = LBA48_FLAG;
        words[LBA48_WORD] = 0x1234;
        words[LBA48_WORD + 1] = 0x5678;
        words[LBA48_WORD + 2] = 0x0000;
        words[LBA48_WORD + 3] = 0x0000;
        let info = parse(&words).expect("identify");
        assert!(info.lba48);
        assert_eq!(info.sectors, 0x5678_1234);
    }

    #[test]
    fn falls_back_to_lba28_without_support() {
        let mut words = words_with("Old Disk");
        words[LBA28_WORD] = 0x0000;
        words[LBA28_WORD + 1] = 0x0020;
        words[LBA48_WORD] = 0xFFFF;
        let info = parse(&words).expect("identify");
        assert!(!info.lba48);
        assert_eq!(info.sectors, 0x0020_0000);
    }

    #[test]
    fn ignores_lba48_when_disabled_by_drive() {
        let mut words = words_with("Half Way");
        words[LBA28_WORD + 1] = 0x0010;
        words[SUPPORTED_WORD] = LBA48_FLAG;
        words[LBA48_WORD] = 0x8000;
        let info = parse(&words).expect("identify");
        assert!(!info.lba48);
        assert_eq!(info.sectors, 0x0010_0000);
    }

    #[test]
    fn clamps_capacity_to_addressable_range() {
        let mut words = words_with("Big Disk");
        words[SUPPORTED_WORD] = LBA48_FLAG;
        words[ENABLED_WORD] = LBA48_FLAG;
        words[LBA48_WORD + 3] = 0x0001;
        let info = parse(&words).expect("identify");
        assert_eq!(info.sectors, u32::MAX);
    }

    #[test]
    fn keeps_a_minimal_size_when_drive_reports_nothing() {
        let words = words_with("Zero Disk");
        let info = parse(&words).expect("identify");
        assert_eq!(info.sectors, FALLBACK_SECTORS);
    }

    #[test]
    fn trims_and_cleans_the_model() {
        let words = words_with("  Test Drive  ");
        assert_eq!(model(&words), "Test Drive");
    }

    #[test]
    fn rejects_truncated_identify_data() {
        let words = [0u16; LBA48_WORD];
        assert!(parse(&words).is_none());
    }
}
