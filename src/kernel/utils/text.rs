use core::fmt::{self, Write};
use alloc::string::String;
use alloc::vec::Vec;

pub fn wrap_line(line: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut out = Vec::new();
    let mut rest = line;
    loop {
        if rest.chars().count() <= width {
            out.push(String::from(rest));
            break;
        }
        let mut count = 0;
        let mut end = rest.len();
        let mut space = None;
        for (idx, ch) in rest.char_indices() {
            if count == width {
                end = idx;
                break;
            }
            if ch == ' ' {
                space = Some(idx);
            }
            count += 1;
        }
        let cut = space.filter(|pos| *pos > 0).unwrap_or(end);
        out.push(String::from(rest[..cut].trim_end()));
        rest = rest[cut..].trim_start();
        if rest.is_empty() {
            break;
        }
    }
    out
}

pub fn wrap_px(line: &str, max_px: i32, char_w: &dyn Fn(char) -> i32) -> Vec<String> {
    let max_px = max_px.max(1);
    let mut out = Vec::new();
    let mut current = String::new();
    let mut width = 0i32;
    let mut first_line = true;
    for ch in line.chars() {
        if ch == ' ' && current.is_empty() && !first_line {
            continue;
        }
        let advance = char_w(ch).max(0);
        if width + advance > max_px && !current.is_empty() {
            first_line = false;
            if ch == ' ' {
                out.push(core::mem::take(&mut current));
                width = 0;
                continue;
            }
            match current.rfind(' ') {
                Some(pos) if pos > 0 => {
                    let tail = String::from(current[pos + 1..].trim_start());
                    out.push(String::from(current[..pos].trim_end()));
                    current = tail;
                    width = current.chars().map(|c| char_w(c).max(0)).sum();
                }
                _ => {
                    out.push(core::mem::take(&mut current));
                    width = 0;
                }
            }
        }
        current.push(ch);
        width += advance;
    }
    out.push(current);
    out
}

pub struct StackText<'a> {
    buffer: &'a mut [u8],
    length: usize,
}

impl<'a> StackText<'a> {
    pub fn new(buffer: &'a mut [u8]) -> Self {
        Self { buffer, length: 0 }
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buffer[..self.length]).unwrap_or("")
    }

    pub fn finish(self) -> &'a str {
        let bytes: &'a [u8] = self.buffer;
        core::str::from_utf8(&bytes[..self.length]).unwrap_or("")
    }
}

impl Write for StackText<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let bytes = text.as_bytes();
        let end = self.length + bytes.len();
        if end > self.buffer.len() {
            return Err(fmt::Error);
        }
        self.buffer[self.length..end].copy_from_slice(bytes);
        self.length = end;
        Ok(())
    }
}
