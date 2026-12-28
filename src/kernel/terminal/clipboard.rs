use alloc::string::String;
use super::line_edit;

#[derive(Default, Clone)]
pub struct Clipboard {
    text: String,
}

impl Clipboard {
    pub fn new() -> Self {
        Self {
            text: String::new(),
        }
    }

    pub fn set(&mut self, text: String) {
        self.text = text;
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PasteOutcome {
    Empty,
    Inserted,
    Rejected,
}

pub fn paste_line(
    text: &str,
    input: &mut String,
    cursor: &mut usize,
    limit: usize,
) -> PasteOutcome {
    if text.is_empty() {
        return PasteOutcome::Empty;
    }
    let line = text.trim_end_matches(|ch| ch == '\r' || ch == '\n');
    if line.is_empty() {
        return PasteOutcome::Empty;
    }
    if line.contains('\n')
        || line.contains('\r')
        || input.len() + line.len() > limit
    {
        return PasteOutcome::Rejected;
    }
    let mut changed = false;
    for ch in line.chars() {
        if ch.is_control() {
            continue;
        }
        if !line_edit::insert(input, cursor, ch, limit) {
            break;
        }
        changed = true;
    }
    if changed {
        PasteOutcome::Inserted
    } else {
        PasteOutcome::Empty
    }
}

fn append_row(out: &mut String, text: &str, continuation: bool, started: &mut bool) {
    if *started && !continuation {
        out.push('\n');
    }
    out.push_str(text);
    *started = true;
}

pub fn join_rows<'a, I>(rows: I) -> String
where
    I: IntoIterator<Item = (&'a str, bool)>,
{
    let mut out = String::new();
    let mut started = false;
    for (text, continuation) in rows {
        append_row(&mut out, text, continuation, &mut started);
    }
    out
}

pub fn range_text<'a, F>(line_at: F, start: usize, end: usize) -> String
where
    F: Fn(usize) -> Option<(&'a str, bool)>,
{
    let mut out = String::new();
    let mut started = false;
    for row in start..end {
        let Some((text, continuation)) = line_at(row) else {
            break;
        };
        append_row(&mut out, text, continuation, &mut started);
    }
    out
}

pub fn selection_text<'a, F>(
    line_at: F,
    start: (usize, usize),
    end: (usize, usize),
) -> Option<String>
where
    F: Fn(usize) -> Option<(&'a str, bool)>,
{
    if start == end {
        return None;
    }
    let mut out = String::new();
    let mut started = false;
    for row in start.0..=end.0 {
        let (line, continuation) = line_at(row)?;
        let from = if row == start.0 { start.1 } else { 0 }.min(line.len());
        let to = if row == end.0 { end.1 } else { line.len() }.min(line.len());
        if from >= to {
            if row != start.0 && row != end.0 {
                append_row(&mut out, "", continuation, &mut started);
            }
            continue;
        }
        let Some(part) = line.get(from..to) else {
            return None;
        };
        append_row(&mut out, part, continuation, &mut started);
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}
