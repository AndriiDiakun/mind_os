use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Ordering;

use super::nfc_tables::{COMBINING_CLASS, COMPOSITION, DECOMPOSITION};

const S_BASE: u32 = 0xAC00;
const L_BASE: u32 = 0x1100;
const V_BASE: u32 = 0x1161;
const T_BASE: u32 = 0x11A7;
const L_COUNT: u32 = 19;
const V_COUNT: u32 = 21;
const T_COUNT: u32 = 28;
const N_COUNT: u32 = V_COUNT * T_COUNT;
const S_COUNT: u32 = L_COUNT * N_COUNT;

fn decomposition(code: u32) -> Option<&'static [u32]> {
    DECOMPOSITION
        .binary_search_by_key(&code, |entry| entry.0)
        .ok()
        .map(|index| DECOMPOSITION[index].1)
}

fn combining_class(ch: char) -> u8 {
    let code = ch as u32;
    match COMBINING_CLASS.binary_search_by(|&(start, end, _)| {
        if code < start {
            Ordering::Greater
        } else if code > end {
            Ordering::Less
        } else {
            Ordering::Equal
        }
    }) {
        Ok(index) => COMBINING_CLASS[index].2,
        Err(_) => 0,
    }
}

fn compose_pair(first: char, second: char) -> Option<char> {
    let left = first as u32;
    let right = second as u32;

    if (L_BASE..L_BASE + L_COUNT).contains(&left) && (V_BASE..V_BASE + V_COUNT).contains(&right) {
        let index = ((left - L_BASE) * V_COUNT + (right - V_BASE)) * T_COUNT;
        return char::from_u32(S_BASE + index);
    }
    if (S_BASE..S_BASE + S_COUNT).contains(&left) && (left - S_BASE).is_multiple_of(T_COUNT) {
        let tail = right.wrapping_sub(T_BASE);
        if (1..T_COUNT).contains(&tail) {
            return char::from_u32(left + tail);
        }
    }

    let key = ((left as u64) << 32) | right as u64;
    COMPOSITION
        .binary_search_by_key(&key, |entry| entry.0)
        .ok()
        .and_then(|index| char::from_u32(COMPOSITION[index].1))
}

fn decompose_into(ch: char, out: &mut Vec<char>) {
    let code = ch as u32;
    if (S_BASE..S_BASE + S_COUNT).contains(&code) {
        let index = code - S_BASE;
        let lead = L_BASE + index / N_COUNT;
        let vowel = V_BASE + (index % N_COUNT) / T_COUNT;
        let tail = index % T_COUNT;
        if let Some(symbol) = char::from_u32(lead) {
            out.push(symbol);
        }
        if let Some(symbol) = char::from_u32(vowel) {
            out.push(symbol);
        }
        if tail != 0 {
            if let Some(symbol) = char::from_u32(T_BASE + tail) {
                out.push(symbol);
            }
        }
        return;
    }

    match decomposition(code) {
        Some(parts) => {
            for &part in parts {
                if let Some(symbol) = char::from_u32(part) {
                    out.push(symbol);
                }
            }
        }
        None => out.push(ch),
    }
}

fn reorder(chars: &mut [char]) {
    let mut start = 0usize;
    while start < chars.len() {
        if combining_class(chars[start]) == 0 {
            start += 1;
            continue;
        }
        let mut end = start;
        while end < chars.len() && combining_class(chars[end]) != 0 {
            end += 1;
        }
        for index in start + 1..end {
            let mut position = index;
            while position > start
                && combining_class(chars[position - 1]) > combining_class(chars[position])
            {
                chars.swap(position - 1, position);
                position -= 1;
            }
        }
        start = end;
    }
}

fn compose(chars: Vec<char>) -> String {
    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    let mut starter: Option<usize> = None;
    let mut last_class = 0u8;

    for ch in chars {
        let class = combining_class(ch);
        if let Some(position) = starter {
            if last_class == 0 || last_class < class {
                if let Some(merged) = compose_pair(out[position], ch) {
                    out[position] = merged;
                    continue;
                }
            }
        }
        if class == 0 {
            starter = Some(out.len());
        }
        last_class = class;
        out.push(ch);
    }

    out.into_iter().collect()
}

pub fn normalize(text: &str) -> String {
    if text.is_ascii() {
        return String::from(text);
    }
    let mut chars = Vec::with_capacity(text.len());
    for ch in text.chars() {
        decompose_into(ch, &mut chars);
    }
    reorder(&mut chars);
    compose(chars)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(text: &str, expected: &str) {
        assert_eq!(normalize(text), expected, "text {text:?}");
    }

    #[test]
    fn keeps_ascii_untouched() {
        check("", "");
        check("plain ascii text\n\t", "plain ascii text\n\t");
    }

    #[test]
    fn composes_precomposed_forms() {
        check("e\u{301}", "\u{e9}");
        check("\u{212b}", "\u{c5}");
        check("\u{2126}", "\u{3a9}");
        check("cafe\u{301} nai\u{308}ve", "caf\u{e9} na\u{ef}ve");
    }

    #[test]
    fn honours_composition_exclusions() {
        check("\u{958}", "\u{915}\u{93c}");
        check("\u{344}", "\u{308}\u{301}");
    }

    #[test]
    fn orders_combining_marks() {
        check("a\u{301}\u{327}", "\u{e1}\u{327}");
        check("a\u{327}\u{301}", "\u{e1}\u{327}");
        check("a\u{30a}\u{301}\u{327}", "\u{1fb}\u{327}");
    }

    #[test]
    fn folds_hangul_jamo() {
        check("\u{1100}\u{1161}", "\u{ac00}");
        check("\u{1100}\u{1161}\u{11a8}", "\u{ac01}");
        check("\u{ac00}\u{11a8}", "\u{ac01}");
        check(
            "\u{1100}\u{1161}\u{11a8}\u{1100}\u{1161}",
            "\u{ac01}\u{ac00}",
        );
    }

    #[test]
    fn is_idempotent() {
        for text in [
            "a\u{301}",
            "\u{1100}\u{1161}\u{11a8}",
            "\u{958}",
            "x\u{327}\u{301}",
        ] {
            let once = normalize(text);
            assert_eq!(normalize(&once), once);
        }
    }

    #[test]
    fn matches_python_unicodedata() {
        let cases = include_str!("../../../../fixtures/nfc_cases.txt");
        let mut checked = 0usize;
        for line in cases.lines() {
            let Some((input, expected)) = line.split_once('|') else {
                continue;
            };
            let text = from_hex(input);
            let want = from_hex(expected);
            let got = normalize(&text);
            assert_eq!(got, want, "input {input:?}");
            assert_eq!(normalize(&got), got);
            checked += 1;
        }
        assert!(checked > 4000, "only {checked} cases");
    }

    fn from_hex(text: &str) -> String {
        let mut out = String::new();
        for word in text.split_whitespace() {
            let code = u32::from_str_radix(word, 16).expect("hex");
            out.push(char::from_u32(code).expect("scalar"));
        }
        out
    }
}
