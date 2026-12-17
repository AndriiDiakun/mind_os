use alloc::vec::Vec;

use crate::tokenizer::unicode;

const CONTRACTIONS: [&str; 7] = ["'s", "'t", "'re", "'ve", "'m", "'ll", "'d"];

pub fn split(chars: &[char]) -> Vec<(usize, usize)> {
    let mut pieces = Vec::new();
    let mut position = 0usize;
    while position < chars.len() {
        let end = next_piece(chars, position);
        pieces.push((position, end));
        position = end;
    }
    pieces
}

fn next_piece(chars: &[char], start: usize) -> usize {
    if let Some(end) = contraction(chars, start) {
        return end;
    }

    let code = chars[start] as u32;
    if unicode::is_letter(code) {
        return letter_run(chars, start);
    }

    let prefix_allowed = !matches!(chars[start], '\r' | '\n') && !unicode::is_number(code);
    if prefix_allowed && start + 1 < chars.len() && unicode::is_letter(chars[start + 1] as u32) {
        return letter_run(chars, start + 1);
    }

    if unicode::is_number(code) {
        return start + 1;
    }

    if let Some(end) = symbol_run(chars, start) {
        return end;
    }

    if unicode::is_whitespace(code) {
        return whitespace_run(chars, start);
    }

    start + 1
}

fn contraction(chars: &[char], start: usize) -> Option<usize> {
    if chars[start] != '\'' {
        return None;
    }
    for candidate in CONTRACTIONS {
        let length = candidate.chars().count();
        if start + length > chars.len() {
            continue;
        }
        let matched = candidate
            .chars()
            .enumerate()
            .all(|(offset, want)| fold(chars[start + offset]) == want);
        if matched {
            return Some(start + length);
        }
    }
    None
}

fn fold(ch: char) -> char {
    if ch.is_ascii_uppercase() {
        ch.to_ascii_lowercase()
    } else {
        ch
    }
}

fn letter_run(chars: &[char], start: usize) -> usize {
    let mut end = start;
    while end < chars.len() && unicode::is_letter(chars[end] as u32) {
        end += 1;
    }
    end
}

fn is_symbol(ch: char) -> bool {
    let code = ch as u32;
    !unicode::is_whitespace(code) && !unicode::is_letter(code) && !unicode::is_number(code)
}

fn symbol_run(chars: &[char], start: usize) -> Option<usize> {
    let mut position = start;
    if chars[position] == ' ' {
        position += 1;
    }
    let mut end = position;
    while end < chars.len() && is_symbol(chars[end]) {
        end += 1;
    }
    if end == position {
        return None;
    }
    while end < chars.len() && matches!(chars[end], '\r' | '\n') {
        end += 1;
    }
    Some(end)
}

fn whitespace_end(chars: &[char], start: usize) -> usize {
    let mut end = start;
    while end < chars.len() && unicode::is_whitespace(chars[end] as u32) {
        end += 1;
    }
    end
}

fn whitespace_run(chars: &[char], start: usize) -> usize {
    let end = whitespace_end(chars, start);
    if matches!(chars[end - 1], '\r' | '\n') {
        return end;
    }
    if end == chars.len() {
        return end;
    }
    if end - start >= 2 {
        return end - 1;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;
    use alloc::vec::Vec;

    fn pieces(text: &str) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        split(&chars)
            .into_iter()
            .map(|(start, end)| chars[start..end].iter().collect())
            .collect()
    }

    fn expect(text: &str, expected: &[&str]) {
        assert_eq!(pieces(text), expected, "text {text:?}");
    }

    #[test]
    fn splits_words_and_punctuation() {
        expect("Hello, world!", &["Hello", ",", " world", "!"]);
        expect(
            "self.foo_bar() -> u32",
            &["self", ".foo", "_bar", "()", " ->", " u", "3", "2"],
        );
    }

    #[test]
    fn splits_digits_one_by_one() {
        expect(
            "1234567890",
            &["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
        );
        expect("3.14", &["3", ".", "1", "4"]);
    }

    #[test]
    fn handles_whitespace_runs() {
        expect("a  b   c", &["a", " ", " b", "  ", " c"]);
        expect("   ", &["   "]);
        expect(
            "  leading and trailing  ",
            &[" ", " leading", " and", " trailing", "  "],
        );
    }

    #[test]
    fn handles_newlines() {
        expect(
            "line1\nline2\r\nline3\n\nline4",
            &[
                "line", "1", "\n", "line", "2", "\r\n", "line", "3", "\n\n", "line", "4",
            ],
        );
        expect(
            "fn main() {\n    println!(\"hi\");\n}",
            &[
                "fn", " main", "()", " {\n", "   ", " println", "!(\"", "hi", "\");\n", "}",
            ],
        );
    }

    #[test]
    fn handles_tabs() {
        expect("a\tb\t\tc", &["a", "\tb", "\t", "\tc"]);
    }

    #[test]
    fn splits_contractions() {
        expect(
            "don't DON'T it's I'M we'll",
            &[
                "don", "'t", " DON", "'T", " it", "'s", " I", "'M", " we", "'ll",
            ],
        );
    }

    #[test]
    fn keeps_symbol_run_as_one_piece() {
        expect("!!!???...---___", &["!!!???...---___"]);
    }

    #[test]
    fn keeps_cjk_and_emoji_together() {
        expect("你好，世界", &["你好", "，世界"]);
        expect("hello 🙂🚀 world", &["hello", " 🙂🚀", " world"]);
    }
}
