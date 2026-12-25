extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec;

#[path = "../src/kernel/terminal/history.rs"]
mod history;

#[test]
fn remembers_unique_commands_in_recent_order() {
    let mut entries = vec![];
    for command in ["alpha", "beta", "gamma"] {
        history::remember(&mut entries, command);
    }
    for _ in 0..10 {
        history::remember(&mut entries, "beta");
        history::remember(&mut entries, "gamma");
    }
    assert_eq!(
        entries,
        vec![
            String::from("alpha"),
            String::from("beta"),
            String::from("gamma")
        ]
    );
}

#[test]
fn ignores_blank_commands_and_repeated_input() {
    let mut entries = vec![];
    history::remember(&mut entries, "");
    history::remember(&mut entries, "   ");
    history::remember(&mut entries, "pwd");
    history::remember(&mut entries, "pwd");
    assert_eq!(entries, vec![String::from("pwd")]);
}

#[test]
fn evicts_oldest_unique_commands_at_limit() {
    let mut entries = vec![];
    for index in 0..=history::HISTORY_LIMIT {
        let command = format!("cmd{}", index);
        history::remember(&mut entries, &command);
    }
    assert_eq!(entries.len(), history::HISTORY_LIMIT);
    assert_eq!(entries.first().map(String::as_str), Some("cmd1"));
    let last = format!("cmd{}", history::HISTORY_LIMIT);
    assert_eq!(entries.last().map(String::as_str), Some(last.as_str()));
}
