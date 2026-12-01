use alloc::string::String;
use alloc::vec::Vec;

use super::line_edit;

pub const EDITOR_MAX_BYTES: usize = 256 * 1024;
const TAB_SPACES: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditorError {
    TooLarge,
    Binary,
}

#[derive(Debug)]
pub struct Editor {
    path: String,
    lines: Vec<String>,
    row: usize,
    col: usize,
    scroll: usize,
    bytes: usize,
    modified: bool,
}

impl Editor {
    pub fn from_bytes(path: String, data: &[u8]) -> Result<Self, EditorError> {
        if data.len() > EDITOR_MAX_BYTES {
            return Err(EditorError::TooLarge);
        }
        let text = core::str::from_utf8(data).map_err(|_| EditorError::Binary)?;
        let mut normalized = String::with_capacity(text.len());
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    normalized.push('\n');
                }
                '\t' => {
                    for _ in 0..TAB_SPACES {
                        normalized.push(' ');
                    }
                }
                '\n' => normalized.push('\n'),
                ch if ch.is_control() => return Err(EditorError::Binary),
                ch => normalized.push(ch),
            }
        }
        if normalized.len() > EDITOR_MAX_BYTES {
            return Err(EditorError::TooLarge);
        }
        let mut lines: Vec<String> = normalized.split('\n').map(String::from).collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        let bytes = normalized.len();
        Ok(Self {
            path,
            lines,
            row: 0,
            col: 0,
            scroll: 0,
            bytes,
            modified: false,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = String::with_capacity(self.bytes);
        for (index, line) in self.lines.iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            out.push_str(line);
        }
        out.into_bytes()
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn modified(&self) -> bool {
        self.modified
    }

    pub fn mark_saved(&mut self) {
        self.modified = false;
    }

    pub fn row(&self) -> usize {
        self.row
    }

    pub fn col(&self) -> usize {
        self.col
    }

    pub fn scroll(&self) -> usize {
        self.scroll
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn line(&self, index: usize) -> &str {
        self.lines.get(index).map_or("", |line| line.as_str())
    }

    pub fn insert_char(&mut self, ch: char) -> bool {
        if ch.is_control() {
            return false;
        }
        if self.bytes + ch.len_utf8() > EDITOR_MAX_BYTES {
            return false;
        }
        let line = &mut self.lines[self.row];
        if !line_edit::insert(line, &mut self.col, ch, usize::MAX) {
            return false;
        }
        self.bytes += ch.len_utf8();
        self.modified = true;
        true
    }

    pub fn insert_spaces(&mut self, count: usize) -> bool {
        let mut inserted = false;
        for _ in 0..count {
            if !self.insert_char(' ') {
                break;
            }
            inserted = true;
        }
        inserted
    }

    pub fn insert_text(&mut self, text: &str) -> bool {
        let room = EDITOR_MAX_BYTES.saturating_sub(self.bytes);
        if room == 0 {
            return false;
        }
        let normalized = normalize_paste(text, room);
        if normalized.is_empty() {
            return false;
        }
        self.bytes += normalized.len();
        self.modified = true;
        let mut parts = normalized.split('\n');
        let first = parts.next().unwrap_or("");
        let rest: Vec<&str> = parts.collect();
        let line = &mut self.lines[self.row];
        let tail = line.split_off(self.col);
        line.push_str(first);
        self.col = line.len();
        if rest.is_empty() {
            self.lines[self.row].push_str(&tail);
            return true;
        }
        let mut inserted = Vec::with_capacity(rest.len());
        for (index, part) in rest.iter().enumerate() {
            let mut value = String::from(*part);
            if index + 1 == rest.len() {
                value.push_str(&tail);
            }
            inserted.push(value);
        }
        let insert_at = self.row + 1;
        self.row += rest.len();
        self.col = rest.last().map_or(0, |part| part.len());
        self.lines.splice(insert_at..insert_at, inserted);
        true
    }

    pub fn newline(&mut self) -> bool {
        if self.bytes + 1 > EDITOR_MAX_BYTES {
            return false;
        }
        let tail = self.lines[self.row].split_off(self.col);
        self.lines.insert(self.row + 1, tail);
        self.row += 1;
        self.col = 0;
        self.bytes += 1;
        self.modified = true;
        true
    }

    pub fn backspace(&mut self) -> bool {
        let before = self.lines[self.row].len();
        if line_edit::backspace(&mut self.lines[self.row], &mut self.col) {
            self.bytes -= before - self.lines[self.row].len();
            self.modified = true;
            return true;
        }
        if self.row == 0 {
            return false;
        }
        let line = self.lines.remove(self.row);
        self.row -= 1;
        self.col = self.lines[self.row].len();
        self.lines[self.row].push_str(&line);
        self.bytes -= 1;
        self.modified = true;
        true
    }

    pub fn delete(&mut self) -> bool {
        let before = self.lines[self.row].len();
        if line_edit::delete(&mut self.lines[self.row], &mut self.col) {
            self.bytes -= before - self.lines[self.row].len();
            self.modified = true;
            return true;
        }
        if self.row + 1 >= self.lines.len() {
            return false;
        }
        let next = self.lines.remove(self.row + 1);
        self.lines[self.row].push_str(&next);
        self.bytes -= 1;
        self.modified = true;
        true
    }

    pub fn left(&mut self) -> bool {
        if self.col > 0 {
            self.col = line_edit::prev_boundary(&self.lines[self.row], self.col);
            return true;
        }
        if self.row == 0 {
            return false;
        }
        self.row -= 1;
        self.col = self.lines[self.row].len();
        true
    }

    pub fn right(&mut self) -> bool {
        if self.col < self.lines[self.row].len() {
            self.col = line_edit::next_boundary(&self.lines[self.row], self.col);
            return true;
        }
        if self.row + 1 >= self.lines.len() {
            return false;
        }
        self.row += 1;
        self.col = 0;
        true
    }

    pub fn home(&mut self) -> bool {
        if self.col == 0 {
            return false;
        }
        self.col = 0;
        true
    }

    pub fn end(&mut self) -> bool {
        let end = self.lines[self.row].len();
        if self.col == end {
            return false;
        }
        self.col = end;
        true
    }

    pub fn up(&mut self) -> bool {
        if self.row == 0 {
            return false;
        }
        self.move_row(self.row - 1)
    }

    pub fn down(&mut self) -> bool {
        if self.row + 1 >= self.lines.len() {
            return false;
        }
        self.move_row(self.row + 1)
    }

    fn move_row(&mut self, row: usize) -> bool {
        let column = char_count(&self.lines[self.row], self.col);
        self.row = row;
        self.col = byte_at_char(&self.lines[self.row], column);
        true
    }

    pub fn click<F>(&mut self, row: usize, x: i32, width: F) -> bool
    where
        F: Fn(char) -> i32,
    {
        let row = row.min(self.lines.len().saturating_sub(1));
        let line = &self.lines[row];
        let col = line_edit::cursor_at_x(line, 0, line.len(), x, width);
        let changed = row != self.row || col != self.col;
        self.row = row;
        self.col = col;
        changed
    }

    pub fn ensure_visible(&mut self, rows: usize) -> bool {
        let rows = rows.max(1);
        let previous = self.scroll;
        if self.row < self.scroll {
            self.scroll = self.row;
        } else if self.row >= self.scroll + rows {
            self.scroll = self.row + 1 - rows;
        }
        let max_scroll = self.lines.len().saturating_sub(rows);
        if self.scroll > max_scroll {
            self.scroll = max_scroll;
        }
        self.scroll != previous
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

fn char_count(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].chars().count()
}

fn byte_at_char(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(offset, _)| offset)
}

fn normalize_paste(text: &str, room: usize) -> String {
    let mut out = String::new();
    let mut prev_cr = false;
    for ch in text.chars() {
        if ch == '\n' && prev_cr {
            prev_cr = false;
            continue;
        }
        prev_cr = ch == '\r';
        let cost = match ch {
            '\r' | '\n' => 1,
            '\t' => TAB_SPACES,
            c if c.is_control() => continue,
            c => c.len_utf8(),
        };
        if out.len() + cost > room {
            break;
        }
        match ch {
            '\r' | '\n' => out.push('\n'),
            '\t' => {
                for _ in 0..TAB_SPACES {
                    out.push(' ');
                }
            }
            c => out.push(c),
        }
    }
    out
}
