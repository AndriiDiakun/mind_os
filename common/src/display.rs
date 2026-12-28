pub fn fallback(ch: char) -> Option<&'static str> {
    match ch {
        '\u{2014}' => Some(" - "),
        '\u{2013}' => Some("-"),
        '\u{2018}' | '\u{2019}' => Some("'"),
        '\u{201c}' | '\u{201d}' => Some("\""),
        '\u{2026}' => Some("..."),
        '\u{00b1}' => Some("+/-"),
        '\u{00a0}' | '\u{202f}' => Some(" "),
        '\u{2212}' => Some("-"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::fallback;

    #[test]
    fn maps_unsupported_typographic_punctuation() {
        assert_eq!(fallback('\u{2014}'), Some(" - "));
        assert_eq!(fallback('\u{2019}'), Some("'"));
        assert_eq!(fallback('\u{2026}'), Some("..."));
        assert_eq!(fallback('\u{00b1}'), Some("+/-"));
        assert_eq!(fallback('a'), None);
        assert_eq!(fallback('ї'), None);
    }
}
