extern crate alloc;

use alloc::string::String;

#[path = "../src/kernel/terminal/line_edit.rs"]
mod line_edit;

#[path = "../src/kernel/terminal/clipboard.rs"]
mod clipboard;

use clipboard::{Clipboard, PasteOutcome};

fn rows<'a>(lines: &'a [(&'a str, bool)]) -> impl Fn(usize) -> Option<(&'a str, bool)> + '_ {
    move |index| lines.get(index).copied()
}

#[test]
fn clipboard_tracks_text_and_emptiness() {
    let mut clipboard = Clipboard::new();
    assert!(clipboard.is_empty());
    clipboard.set(String::from("hello"));
    assert_eq!(clipboard.text(), "hello");
    assert!(!clipboard.is_empty());
}

#[test]
fn paste_inserts_single_line_at_cursor() {
    let mut input = String::from("ab");
    let mut cursor = 1;
    let outcome = clipboard::paste_line("XY", &mut input, &mut cursor, 16);
    assert_eq!(outcome, PasteOutcome::Inserted);
    assert_eq!(input, "aXYb");
    assert_eq!(cursor, 3);
}

#[test]
fn paste_keeps_utf8_and_skips_controls() {
    let mut input = String::from("a");
    let mut cursor = 1;
    let outcome = clipboard::paste_line("б\tв", &mut input, &mut cursor, 16);
    assert_eq!(outcome, PasteOutcome::Inserted);
    assert_eq!(input, "aбв");
    assert_eq!(cursor, input.len());
}

#[test]
fn paste_returns_empty_for_empty_or_control_only_text() {
    let mut input = String::from("a");
    let mut cursor = 1;
    assert_eq!(
        clipboard::paste_line("", &mut input, &mut cursor, 16),
        PasteOutcome::Empty
    );
    assert_eq!(
        clipboard::paste_line("\n", &mut input, &mut cursor, 16),
        PasteOutcome::Empty
    );
    assert_eq!(
        clipboard::paste_line("\u{7}", &mut input, &mut cursor, 16),
        PasteOutcome::Empty
    );
    assert_eq!(input, "a");
}

#[test]
fn paste_accepts_one_trailing_newline() {
    let mut input = String::new();
    let mut cursor = 0;
    let outcome = clipboard::paste_line("echo ok\n", &mut input, &mut cursor, 16);
    assert_eq!(outcome, PasteOutcome::Inserted);
    assert_eq!(input, "echo ok");
    assert_eq!(cursor, 7);
}

#[test]
fn paste_rejects_multiline_and_overflow() {
    let mut input = String::from("ab");
    let mut cursor = 2;
    assert_eq!(
        clipboard::paste_line("one\ntwo", &mut input, &mut cursor, 64),
        PasteOutcome::Rejected
    );
    assert_eq!(
        clipboard::paste_line("long", &mut input, &mut cursor, 5),
        PasteOutcome::Rejected
    );
    assert_eq!(input, "ab");
    assert_eq!(cursor, 2);
}

#[test]
fn join_rows_separates_logical_lines_and_joins_wraps() {
    let lines = [("abcd", false), ("efgh", true), ("next", false)];
    assert_eq!(
        clipboard::join_rows(lines.iter().map(|(text, cont)| (*text, *cont))),
        "abcdefgh\nnext"
    );
}

#[test]
fn selection_text_joins_wrapped_rows_without_newline() {
    let lines = [("abcd", false), ("efgh", true)];
    let text = clipboard::selection_text(rows(&lines), (0, 1), (1, 3));
    assert_eq!(text.as_deref(), Some("bcdefg"));
}

#[test]
fn selection_text_keeps_real_line_breaks_and_ignores_empty_edges() {
    let lines = [("first", false), ("second", false)];
    assert_eq!(
        clipboard::selection_text(rows(&lines), (0, 0), (1, 0))
            .as_deref(),
        Some("first")
    );
    assert_eq!(
        clipboard::selection_text(rows(&lines), (0, 0), (1, 6))
            .as_deref(),
        Some("first\nsecond")
    );
    assert_eq!(
        clipboard::selection_text(rows(&lines), (0, 5), (1, 6))
            .as_deref(),
        Some("second")
    );
}

#[test]
fn selection_text_returns_none_for_empty_or_missing_rows() {
    let lines = [("first", false)];
    assert_eq!(clipboard::selection_text(rows(&lines), (0, 1), (0, 1)), None);
    assert_eq!(clipboard::selection_text(rows(&lines), (0, 0), (1, 1)), None);
}

#[test]
fn range_text_joins_only_requested_rows() {
    let lines = [("head", false), ("one", false), ("two", false)];
    let text = clipboard::range_text(rows(&lines), 1, 3);
    assert_eq!(text, "one\ntwo");
}
