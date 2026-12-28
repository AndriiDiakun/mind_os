use core::cmp::Ordering;

use crate::tokenizer::tables::{
    LETTER_RANGES, LOWER_WORD_RANGES, NUMBER_RANGES, UPPER_WORD_RANGES,
};

const WHITESPACE_RANGES: &[(u32, u32)] = &[
    (0x0009, 0x000D),
    (0x0020, 0x0020),
    (0x0085, 0x0085),
    (0x00A0, 0x00A0),
    (0x1680, 0x1680),
    (0x2000, 0x200A),
    (0x2028, 0x2029),
    (0x202F, 0x202F),
    (0x205F, 0x205F),
    (0x3000, 0x3000),
];

fn inside(ranges: &[(u32, u32)], code: u32) -> bool {
    ranges
        .binary_search_by(|&(start, end)| {
            if code < start {
                Ordering::Greater
            } else if code > end {
                Ordering::Less
            } else {
                Ordering::Equal
            }
        })
        .is_ok()
}

pub fn is_letter(code: u32) -> bool {
    inside(LETTER_RANGES, code)
}

pub fn is_number(code: u32) -> bool {
    inside(NUMBER_RANGES, code)
}

pub fn is_whitespace(code: u32) -> bool {
    inside(WHITESPACE_RANGES, code)
}

pub fn is_upper_word(code: u32) -> bool {
    inside(UPPER_WORD_RANGES, code)
}

pub fn is_lower_word(code: u32) -> bool {
    inside(LOWER_WORD_RANGES, code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_categories() {
        assert!(is_letter('a' as u32));
        assert!(is_letter('Я' as u32));
        assert!(is_letter('你' as u32));
        assert!(!is_letter('1' as u32));
        assert!(!is_letter(' ' as u32));

        assert!(is_number('7' as u32));
        assert!(is_number('٣' as u32));
        assert!(!is_number('a' as u32));

        assert!(is_whitespace(' ' as u32));
        assert!(is_whitespace('\n' as u32));
        assert!(is_whitespace('\u{3000}' as u32));
        assert!(!is_whitespace('.' as u32));
    }

    #[test]
    fn classifies_case_and_mark_classes() {
        assert!(is_upper_word('A' as u32));
        assert!(!is_upper_word('a' as u32));
        assert!(!is_lower_word('A' as u32));
        assert!(is_lower_word('a' as u32));
        assert!(is_upper_word('Ж' as u32));
        assert!(!is_lower_word('Ж' as u32));
        assert!(is_lower_word('ж' as u32));
        assert!(is_upper_word('中' as u32));
        assert!(is_lower_word('中' as u32));
        assert!(is_upper_word(0x0301));
        assert!(is_lower_word(0x0301));
        assert!(!is_upper_word('1' as u32));
        assert!(!is_lower_word(' ' as u32));
    }
}
