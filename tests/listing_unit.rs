extern crate alloc;

#[path = "../common/src/format.rs"]
mod format;

#[path = "../common/src/listing.rs"]
mod listing;

use alloc::string::String;
use listing::{columns, layout_rows, Item, RowKind, SEPARATOR};

fn dir(name: &str) -> Item<'_> {
    Item {
        name,
        is_dir: true,
        size: 0,
    }
}

fn file(name: &str, size: u64) -> Item<'_> {
    Item {
        name,
        is_dir: false,
        size,
    }
}

fn render(items: &[Item<'_>], width: usize) -> Vec<(String, RowKind)> {
    let mut rows = Vec::new();
    layout_rows(items, width, |text, kind| {
        rows.push((String::from(text), kind));
    });
    rows
}

fn cells(text: &str) -> Vec<&str> {
    text.split('|').map(str::trim).collect()
}

#[test]
fn column_count_follows_width() {
    assert_eq!(columns(500), 3);
    assert_eq!(columns(120), 3);
    assert_eq!(columns(90), 3);
    assert_eq!(columns(89), 2);
    assert_eq!(columns(59), 1);
}

#[test]
fn items_flow_left_to_right() {
    let items = [dir("A"), dir("B"), dir("C"), dir("D")];
    let rows = render(&items, 120);
    assert_eq!(rows.len(), 2);
    let first: Vec<&str> = cells(&rows[0].0)
        .into_iter()
        .map(|cell| cell.trim_start_matches("[DIR] "))
        .collect();
    assert_eq!(first, vec!["A", "B", "C"]);
    assert_eq!(cells(&rows[1].0), vec!["[DIR] D"]);
    assert_eq!(rows[0].1, RowKind::Dir);
}

#[test]
fn directories_and_files_never_share_a_row() {
    let items = [
        dir("Docs"),
        dir("Models"),
        file("alpha.txt", 10),
        file("beta.txt", 20),
    ];
    let rows = render(&items, 120);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].1, RowKind::Dir);
    assert_eq!(rows[1].1, RowKind::File);
    assert!(rows[0].0.contains("Docs"));
    assert!(rows[0].0.contains("Models"));
    assert!(!rows[0].0.contains("alpha.txt"));
    assert!(rows[1].0.contains("alpha.txt"));
    assert!(rows[1].0.contains("beta.txt"));
}

#[test]
fn long_directory_name_wraps_inside_the_cell() {
    let name = "a_very_long_directory_name_that_needs_several_lines";
    let rows = render(&[dir(name)], 20);
    assert!(rows.len() > 1);
    for (text, _) in &rows {
        assert!(text.chars().count() <= 20);
    }
    let joined: String = rows.iter().map(|(text, _)| text.trim()).collect();
    assert_eq!(joined, String::from("[DIR] ") + name);
}

#[test]
fn size_moves_to_the_next_line_when_needed() {
    let name = "exactly_twenty_chars";
    let rows = render(&[file(name, 42)], 20);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].0, name);
    assert_eq!(rows[1].0.trim(), "(42 B)");
}

#[test]
fn size_uses_human_units() {
    let rows = render(&[file("disk.img", 4 * 1024 * 1024)], 120);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].0.contains("(4 MB)"));
}

#[test]
fn rows_have_a_separator_between_cells() {
    let items = [dir("A"), dir("B"), dir("C")];
    let rows = render(&items, 120);
    assert_eq!(rows[0].0.matches(SEPARATOR).count(), 2);
}

#[test]
fn empty_listing_has_no_rows() {
    assert!(render(&[], 120).is_empty());
}
