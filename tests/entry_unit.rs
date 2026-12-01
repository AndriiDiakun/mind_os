extern crate alloc;

#[path = "../src/kernel/fs/entry.rs"]
mod entry;

use alloc::string::String;
use entry::{sort_for_listing, FsEntry};

fn item(name: &str, is_dir: bool) -> FsEntry {
    FsEntry::new(String::from(name), String::new(), is_dir, 0, 0)
}

fn names(entries: &[FsEntry]) -> Vec<String> {
    entries.iter().map(|entry| entry.name.clone()).collect()
}

#[test]
fn dirs_come_before_files() {
    let mut entries = vec![
        item("zeta.txt", false),
        item("alpha.txt", false),
        item("Models", true),
        item("Boot", true),
    ];
    sort_for_listing(&mut entries);
    assert_eq!(names(&entries), vec!["Boot", "Models", "alpha.txt", "zeta.txt"]);
}

#[test]
fn ordering_ignores_case() {
    let mut entries = vec![
        item("gamma", false),
        item("Beta", false),
        item("alpha", false),
        item("Delta", false),
    ];
    sort_for_listing(&mut entries);
    assert_eq!(names(&entries), vec!["alpha", "Beta", "Delta", "gamma"]);
}

#[test]
fn ordering_handles_cyrillic() {
    let mut entries = vec![
        item("Ялинка", false),
        item("абетка", false),
        item("Бджола", false),
    ];
    sort_for_listing(&mut entries);
    assert_eq!(names(&entries), vec!["абетка", "Бджола", "Ялинка"]);
}

#[test]
fn case_only_ties_are_deterministic() {
    let mut entries = vec![item("readme.txt", false), item("README.txt", false)];
    sort_for_listing(&mut entries);
    assert_eq!(names(&entries), vec!["README.txt", "readme.txt"]);
}

#[test]
fn directories_sort_among_themselves() {
    let mut entries = vec![
        item("b.txt", false),
        item("Src", true),
        item("Docs", true),
        item("a.txt", false),
        item("Assets", true),
    ];
    sort_for_listing(&mut entries);
    assert_eq!(
        names(&entries),
        vec!["Assets", "Docs", "Src", "a.txt", "b.txt"]
    );
}
