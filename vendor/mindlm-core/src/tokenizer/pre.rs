use alloc::vec::Vec;

use crate::tokenizer::unicode;

const CONTRACTIONS: [&str; 7] = ["'s", "'t", "'re", "'ve", "'m", "'ll", "'d"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PreTokenizer {
    Qwen2,
    Llama3,
    Dbrx,
    Tekken,
    SmolLm,
}

impl PreTokenizer {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "qwen2" | "deepseek-r1-qwen" => Some(Self::Qwen2),
            "llama-bpe" => Some(Self::Llama3),
            "dbrx" => Some(Self::Dbrx),
            "tekken" => Some(Self::Tekken),
            "smollm" => Some(Self::SmolLm),
            _ => None,
        }
    }

    pub fn normalizes_nfc(self) -> bool {
        matches!(self, Self::Qwen2 | Self::Llama3)
    }

    pub fn strips_special_whitespace(self) -> bool {
        self == Self::Dbrx
    }

    fn digit_limit(self) -> usize {
        match self {
            Self::Qwen2 | Self::Tekken | Self::SmolLm => 1,
            Self::Llama3 | Self::Dbrx => 3,
        }
    }
}

pub fn split(chars: &[char], kind: PreTokenizer) -> Vec<(usize, usize)> {
    if kind == PreTokenizer::Tekken {
        return split_tekken(chars);
    }
    if kind == PreTokenizer::SmolLm {
        return split_smol_lm(chars);
    }
    let mut pieces = Vec::new();
    let mut position = 0usize;
    while position < chars.len() {
        let end = next_piece(chars, position, kind);
        pieces.push((position, end));
        position = end;
    }
    pieces
}

fn split_smol_lm(chars: &[char]) -> Vec<(usize, usize)> {
    let mut pieces = Vec::new();
    let mut position = 0usize;
    while position < chars.len() {
        if unicode::is_number(chars[position] as u32) {
            pieces.push((position, position + 1));
            position += 1;
            continue;
        }
        let start = position;
        while position < chars.len() && !unicode::is_number(chars[position] as u32) {
            position += 1;
        }
        let mut inner = start;
        while inner < position {
            let end = next_gpt2_piece(chars, inner, position);
            pieces.push((inner, end));
            inner = end;
        }
    }
    pieces
}

fn next_gpt2_piece(chars: &[char], start: usize, end: usize) -> usize {
    if let Some(found) = smol_lm_contraction(chars, start, end) {
        return found;
    }
    let space = chars[start] == ' ';
    let word_start = if space { start + 1 } else { start };
    if word_start < end && unicode::is_letter(chars[word_start] as u32) {
        let mut position = word_start;
        while position < end && unicode::is_letter(chars[position] as u32) {
            position += 1;
        }
        return position;
    }
    if word_start < end && is_symbol(chars[word_start]) {
        let mut position = word_start;
        while position < end && is_symbol(chars[position]) {
            position += 1;
        }
        return position;
    }
    if unicode::is_whitespace(chars[start] as u32) {
        let mut position = start;
        while position < end && unicode::is_whitespace(chars[position] as u32) {
            position += 1;
        }
        if position < end && position - start >= 2 {
            return position - 1;
        }
        return position;
    }
    start + 1
}

fn smol_lm_contraction(chars: &[char], start: usize, end: usize) -> Option<usize> {
    if chars[start] != '\'' {
        return None;
    }
    for candidate in CONTRACTIONS {
        let length = candidate.chars().count();
        if start + length > end {
            continue;
        }
        if candidate
            .chars()
            .enumerate()
            .all(|(offset, want)| chars[start + offset] == want)
        {
            return Some(start + length);
        }
    }
    None
}

fn split_tekken(chars: &[char]) -> Vec<(usize, usize)> {
    let mut pieces = Vec::new();
    let mut position = 0usize;
    while position < chars.len() {
        let end = next_tekken_piece(chars, position);
        pieces.push((position, end));
        position = end;
    }
    pieces
}

fn next_tekken_piece(chars: &[char], start: usize) -> usize {
    if let Some(end) = tekken_word_end(chars, start) {
        return end;
    }
    let code = chars[start] as u32;
    if unicode::is_number(code) {
        return start + 1;
    }
    if let Some(end) = tekken_symbol_run(chars, start) {
        return end;
    }
    if unicode::is_whitespace(code) {
        return whitespace_run(chars, start);
    }
    start + 1
}

fn tekken_prefix(ch: char) -> bool {
    let code = ch as u32;
    !matches!(ch, '\r' | '\n') && !unicode::is_letter(code) && !unicode::is_number(code)
}

fn tekken_word_end(chars: &[char], start: usize) -> Option<usize> {
    if start >= chars.len() {
        return None;
    }
    if tekken_prefix(chars[start]) {
        if let Some(end) = tekken_word_at(chars, start + 1) {
            return Some(end);
        }
    }
    tekken_word_at(chars, start)
}

fn tekken_word_at(chars: &[char], start: usize) -> Option<usize> {
    if start >= chars.len() {
        return None;
    }
    if let Some(end) = tekken_word_branch_lower(chars, start) {
        return Some(end);
    }
    tekken_word_branch_upper(chars, start)
}

fn tekken_word_branch_lower(chars: &[char], start: usize) -> Option<usize> {
    let mut upper_end = start;
    while upper_end < chars.len() && unicode::is_upper_word(chars[upper_end] as u32) {
        upper_end += 1;
    }
    if upper_end < chars.len() && unicode::is_lower_word(chars[upper_end] as u32) {
        let mut end = upper_end + 1;
        while end < chars.len() && unicode::is_lower_word(chars[end] as u32) {
            end += 1;
        }
        return Some(end);
    }
    let mut position = upper_end;
    while position > start {
        position -= 1;
        if unicode::is_lower_word(chars[position] as u32) {
            let mut end = position + 1;
            while end < chars.len() && unicode::is_lower_word(chars[end] as u32) {
                end += 1;
            }
            return Some(end);
        }
    }
    None
}

fn tekken_word_branch_upper(chars: &[char], start: usize) -> Option<usize> {
    if start >= chars.len() || !unicode::is_upper_word(chars[start] as u32) {
        return None;
    }
    let mut end = start + 1;
    while end < chars.len() && unicode::is_upper_word(chars[end] as u32) {
        end += 1;
    }
    while end < chars.len() && unicode::is_lower_word(chars[end] as u32) {
        end += 1;
    }
    Some(end)
}

fn tekken_symbol(ch: char) -> bool {
    let code = ch as u32;
    !unicode::is_whitespace(code) && !unicode::is_letter(code) && !unicode::is_number(code)
}

fn tekken_symbol_run(chars: &[char], start: usize) -> Option<usize> {
    let mut position = start;
    if chars[position] == ' ' {
        position += 1;
    }
    let mut end = position;
    while end < chars.len() && tekken_symbol(chars[end]) {
        end += 1;
    }
    if end == position {
        return None;
    }
    while end < chars.len() && matches!(chars[end], '\r' | '\n' | '/') {
        end += 1;
    }
    Some(end)
}

fn next_piece(chars: &[char], start: usize, kind: PreTokenizer) -> usize {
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
        return number_run(chars, start, kind.digit_limit());
    }

    if let Some(end) = symbol_run(chars, start) {
        return end;
    }

    if unicode::is_whitespace(code) {
        return whitespace_run(chars, start);
    }

    start + 1
}

fn number_run(chars: &[char], start: usize, limit: usize) -> usize {
    let mut end = start;
    while end < chars.len() && end - start < limit && unicode::is_number(chars[end] as u32) {
        end += 1;
    }
    end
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

    fn pieces(text: &str, kind: PreTokenizer) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        split(&chars, kind)
            .into_iter()
            .map(|(start, end)| chars[start..end].iter().collect())
            .collect()
    }

    fn expect(text: &str, expected: &[&str]) {
        assert_eq!(pieces(text, PreTokenizer::Qwen2), expected, "text {text:?}");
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
    fn dbrx_uses_the_llama_bpe_split_without_nfc() {
        let kind = PreTokenizer::from_name("dbrx").expect("dbrx");
        assert_eq!(kind, PreTokenizer::Dbrx);
        assert!(!kind.normalizes_nfc());
        assert!(kind.strips_special_whitespace());
        assert!(PreTokenizer::Qwen2.normalizes_nfc());
        assert!(!PreTokenizer::Qwen2.strips_special_whitespace());
        assert_eq!(pieces("1234567", kind), ["123", "456", "7"]);
    }

    #[test]
    fn llama_bpe_groups_up_to_three_digits() {
        assert_eq!(pieces("1234567", PreTokenizer::Llama3), ["123", "456", "7"]);
        assert_eq!(
            pieces("3.14159", PreTokenizer::Llama3),
            ["3", ".", "141", "59"]
        );
    }

    #[test]
    fn deepseek_reuses_qwen2_pre_tokenization() {
        let kind = PreTokenizer::from_name("deepseek-r1-qwen").expect("deepseek");
        assert_eq!(kind, PreTokenizer::Qwen2);
        assert!(kind.normalizes_nfc());
        assert!(!kind.strips_special_whitespace());
    }

    #[test]
    fn smollm_splits_gpt2_digits_and_whitespace() {
        let kind = PreTokenizer::from_name("smollm").expect("smollm");
        assert_eq!(kind, PreTokenizer::SmolLm);
        assert!(!kind.normalizes_nfc());
        assert!(!kind.strips_special_whitespace());
        assert_eq!(
            pieces("Hello, world!", kind),
            ["Hello", ",", " world", "!"]
        );
        assert_eq!(
            pieces("1234567890 3.14", kind),
            [
                "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", " ", "3", ".", "1", "4"
            ]
        );
        assert_eq!(
            pieces("line1\nline2\r\nline3", kind),
            ["line", "1", "\n", "line", "2", "\r", "\n", "line", "3"]
        );
        assert_eq!(pieces("a\tb\t\tc", kind), ["a", "\t", "b", "\t", "\t", "c"]);
        assert_eq!(
            pieces("a  b   c", kind),
            ["a", " ", " b", "  ", " c"]
        );
        assert_eq!(
            pieces("don't DON'T I'M", kind),
            ["don", "'t", " DON", "'", "T", " I", "'", "M"]
        );
        assert_eq!(pieces("e\u{301}", kind), ["e", "\u{301}"]);
        assert_eq!(pieces("你好，世界", kind), ["你好", "，", "世界"]);
        assert_eq!(
            pieces("hello 🙂🚀 world", kind),
            ["hello", " 🙂🚀", " world"]
        );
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

    fn tekken_pieces(text: &str) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        split(&chars, PreTokenizer::Tekken)
            .into_iter()
            .map(|(start, end)| chars[start..end].iter().collect())
            .collect()
    }

    #[test]
    fn tekken_splits_words_by_case_and_single_digits() {
        assert_eq!(
            tekken_pieces("HelloWorld camelCase ABCd HTTPServer 12345"),
            [
                "Hello", "World", " camel", "Case", " ABCd", " HTTPServer", " ", "1", "2",
                "3", "4", "5"
            ]
        );
        assert_eq!(
            tekken_pieces("def add(a, b) {\n    return a + b;\n}"),
            [
                "def", " add", "(a", ",", " b", ")", " {\n", "   ", " return", " a",
                " +", " b", ";\n", "}"
            ]
        );
        assert_eq!(
            tekken_pieces("ПривітСвіт, 你好🙂!"),
            ["Привіт", "Світ", ",", " 你好", "🙂!"]
        );
    }

    #[test]
    fn tekken_handles_punctuation_slashes_whitespace_and_marks() {
        assert_eq!(
            tekken_pieces("a/b\n\nc\r\nd  e"),
            ["a", "/b", "\n\n", "c", "\r\n", "d", " ", " e"]
        );
        assert_eq!(tekken_pieces("...///"), ["...///"]);
        assert_eq!(tekken_pieces("e\u{0301}x"), ["e\u{0301}x"]);
        assert_eq!(tekken_pieces("中A"), ["中", "A"]);
    }
}
