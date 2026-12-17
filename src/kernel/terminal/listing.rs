use alloc::string::String;
use alloc::vec::Vec;

pub use mindos_common::listing::{Item, RowKind};

pub fn layout(items: &[Item<'_>], total_chars: usize) -> Vec<(String, RowKind)> {
    let mut rows = Vec::new();
    mindos_common::listing::layout_rows(items, total_chars, |text, kind| {
        rows.push((String::from(text), kind));
    });
    rows
}
