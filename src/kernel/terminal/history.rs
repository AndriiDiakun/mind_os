use alloc::string::String;
use alloc::vec::Vec;

pub const HISTORY_LIMIT: usize = 32;

pub fn remember(entries: &mut Vec<String>, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    if let Some(index) = entries.iter().position(|entry| entry == text) {
        entries.remove(index);
    }
    while entries.len() >= HISTORY_LIMIT {
        entries.remove(0);
    }
    entries.push(String::from(text));
}
