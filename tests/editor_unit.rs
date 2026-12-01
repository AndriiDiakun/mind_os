extern crate alloc;

#[path = "../src/kernel/terminal/line_edit.rs"]
mod line_edit;
#[path = "../src/kernel/terminal/editor.rs"]
mod editor;

use editor::{Editor, EditorError, EDITOR_MAX_BYTES};

fn open(text: &str) -> Editor {
    Editor::from_bytes(String::from("notes.txt"), text.as_bytes()).expect("editor")
}

fn unit(_: char) -> i32 {
    1
}

#[test]
fn new_editor_is_empty_and_unmodified() {
    let editor = open("");
    assert_eq!(editor.path(), "notes.txt");
    assert_eq!(editor.line_count(), 1);
    assert_eq!(editor.line(0), "");
    assert_eq!(editor.row(), 0);
    assert_eq!(editor.col(), 0);
    assert!(!editor.modified());
    assert_eq!(editor.to_bytes(), b"");
}

#[test]
fn load_preserves_trailing_newline_as_empty_line() {
    let editor = open("one\ntwo\n");
    assert_eq!(editor.line_count(), 3);
    assert_eq!(editor.line(2), "");
    assert_eq!(editor.to_bytes(), b"one\ntwo\n");
}

#[test]
fn load_normalizes_crlf_and_lone_cr() {
    let editor = open("a\r\nb\rc");
    assert_eq!(editor.line_count(), 3);
    assert_eq!(editor.line(0), "a");
    assert_eq!(editor.line(1), "b");
    assert_eq!(editor.line(2), "c");
    assert_eq!(editor.to_bytes(), b"a\nb\nc");
}

#[test]
fn load_expands_tabs() {
    let editor = open("a\tb");
    assert_eq!(editor.line(0), "a    b");
}

#[test]
fn binary_and_invalid_utf8_are_rejected() {
    assert_eq!(
        Editor::from_bytes(String::from("x"), &[0x00, 0x01]).unwrap_err(),
        EditorError::Binary
    );
    assert_eq!(
        Editor::from_bytes(String::from("x"), &[0xFF, 0xFE]).unwrap_err(),
        EditorError::Binary
    );
}

#[test]
fn oversized_file_is_rejected() {
    let data = alloc::vec![b'a'; EDITOR_MAX_BYTES + 1];
    assert_eq!(
        Editor::from_bytes(String::from("x"), &data).unwrap_err(),
        EditorError::TooLarge
    );
}

#[test]
fn typing_advances_cursor_and_marks_modified() {
    let mut editor = open("");
    assert!(editor.insert_char('a'));
    assert!(editor.insert_char('б'));
    assert_eq!(editor.line(0), "aб");
    assert_eq!(editor.col(), 3);
    assert!(editor.modified());
    assert_eq!(editor.bytes(), 3);
}

#[test]
fn newline_splits_current_line() {
    let mut editor = open("abcd");
    editor.click(0, 2, unit);
    assert!(editor.newline());
    assert_eq!(editor.line(0), "ab");
    assert_eq!(editor.line(1), "cd");
    assert_eq!(editor.row(), 1);
    assert_eq!(editor.col(), 0);
    assert_eq!(editor.to_bytes(), b"ab\ncd");
}

#[test]
fn backspace_joins_lines_and_counts_multibyte() {
    let mut editor = open("aб\ncd");
    editor.click(1, 0, unit);
    assert!(editor.backspace());
    assert_eq!(editor.line_count(), 1);
    assert_eq!(editor.line(0), "aбcd");
    assert_eq!(editor.col(), 3);
    assert_eq!(editor.bytes(), 5);
    assert!(editor.backspace());
    assert_eq!(editor.line(0), "acd");
    assert_eq!(editor.bytes(), 3);
}

#[test]
fn delete_joins_next_line() {
    let mut editor = open("ab\ncd");
    editor.click(0, 2, unit);
    assert!(editor.delete());
    assert_eq!(editor.line(0), "abcd");
    assert_eq!(editor.line_count(), 1);
    assert_eq!(editor.bytes(), 4);
}

#[test]
fn arrows_walk_lines_and_clamp_columns() {
    let mut editor = open("abcdef\nаб");
    editor.click(0, 5, unit);
    assert!(editor.down());
    assert_eq!(editor.row(), 1);
    assert_eq!(editor.col(), 4);
    assert!(editor.up());
    assert_eq!(editor.col(), 2);
}

#[test]
fn home_end_and_horizontal_moves() {
    let mut editor = open("aбc");
    assert!(editor.end());
    assert_eq!(editor.col(), 4);
    assert!(editor.left());
    assert_eq!(editor.col(), 3);
    assert!(editor.home());
    assert_eq!(editor.col(), 0);
    assert!(editor.right());
    assert_eq!(editor.col(), 1);
}

#[test]
fn click_maps_x_to_nearest_boundary() {
    let mut editor = open("abcd");
    assert!(editor.click(0, 2, unit));
    assert_eq!(editor.col(), 2);
    assert!(!editor.click(0, 2, unit));
    assert!(editor.click(99, 99, unit));
    assert_eq!(editor.col(), 4);
}

#[test]
fn ensure_visible_scrolls_to_cursor() {
    let mut editor = open("0\n1\n2\n3\n4\n5");
    editor.click(5, 0, unit);
    assert!(editor.ensure_visible(3));
    assert_eq!(editor.scroll(), 3);
    editor.click(0, 0, unit);
    assert!(editor.ensure_visible(3));
    assert_eq!(editor.scroll(), 0);
}

#[test]
fn save_roundtrip_matches_original_bytes() {
    let source = "Перший рядок\nдругий\n";
    let editor = open(source);
    assert_eq!(editor.to_bytes(), source.as_bytes());
}

#[test]
fn insert_stops_at_byte_limit() {
    let mut editor = open("");
    let chunk = "a".repeat(EDITOR_MAX_BYTES - 1);
    for ch in chunk.chars() {
        assert!(editor.insert_char(ch));
    }
    assert!(editor.insert_char('b'));
    assert!(!editor.insert_char('c'));
    assert_eq!(editor.bytes(), EDITOR_MAX_BYTES);
}

#[test]
fn mark_saved_clears_modified_flag() {
    let mut editor = open("");
    editor.insert_char('x');
    assert!(editor.modified());
    editor.mark_saved();
    assert!(!editor.modified());
}

#[test]
fn paste_multiline_into_empty_editor() {
    let mut editor = open("");
    assert!(editor.insert_text("one\ntwo\nthree"));
    assert_eq!(editor.line_count(), 3);
    assert_eq!(editor.line(0), "one");
    assert_eq!(editor.line(2), "three");
    assert_eq!(editor.row(), 2);
    assert_eq!(editor.col(), 5);
    assert_eq!(editor.to_bytes(), b"one\ntwo\nthree");
}

#[test]
fn paste_inside_line_keeps_tail() {
    let mut editor = open("ac");
    editor.click(0, 1, unit);
    assert!(editor.insert_text("X\nY"));
    assert_eq!(editor.line(0), "aX");
    assert_eq!(editor.line(1), "Yc");
    assert_eq!(editor.row(), 1);
    assert_eq!(editor.col(), 1);
    assert_eq!(editor.to_bytes(), b"aX\nYc");
}

#[test]
fn paste_normalizes_crlf_tabs_and_controls() {
    let mut editor = open("");
    assert!(editor.insert_text("a\r\n\tb\u{7}c\rd"));
    assert_eq!(editor.line(0), "a");
    assert_eq!(editor.line(1), "    bc");
    assert_eq!(editor.line(2), "d");
}

#[test]
fn paste_keeps_cyrillic_and_trailing_newline() {
    let mut editor = open("");
    assert!(editor.insert_text("тест\n"));
    assert_eq!(editor.line(0), "тест");
    assert_eq!(editor.line(1), "");
    assert_eq!(editor.row(), 1);
    assert_eq!(editor.col(), 0);
    assert_eq!(editor.to_bytes(), "тест\n".as_bytes());
}

#[test]
fn paste_respects_byte_limit() {
    let mut editor = open("");
    let full = "a".repeat(EDITOR_MAX_BYTES - 2);
    assert!(editor.insert_text(&full));
    assert!(editor.insert_text("bc"));
    assert_eq!(editor.bytes(), EDITOR_MAX_BYTES);
    assert_eq!(editor.line(0).len(), EDITOR_MAX_BYTES);
    assert!(!editor.insert_text("z"));
    assert_eq!(editor.bytes(), EDITOR_MAX_BYTES);
}

#[test]
fn paste_without_newline_matches_insert_char() {
    let mut editor = open("ab");
    editor.click(0, 1, unit);
    assert!(editor.insert_text("XY"));
    assert_eq!(editor.line(0), "aXYb");
    assert_eq!(editor.col(), 3);
}
