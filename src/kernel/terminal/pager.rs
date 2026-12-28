use alloc::string::String;
use alloc::vec::Vec;
use embedded_graphics::pixelcolor::Rgb888;
use crate::kernel::fs::{FsError, OpenFile, VfsManager};
use crate::kernel::ui::Metrics;
use crate::kernel::utils::text::wrap_px;
use super::clipboard;
use super::theme;

const FILE_CHUNK: usize = 4096;
const TAB_SPACES: u8 = 4;

pub enum PagerState {
    Running,
    Eof,
    Binary,
    Error(FsError),
}

#[derive(Clone)]
pub struct PageLine {
    pub text: String,
    pub color: Rgb888,
    pub continuation: bool,
}

enum FeedResult {
    Pending,
    Char(char),
    Invalid,
}

struct Utf8Stream {
    acc: [u8; 4],
    acc_len: usize,
    need: usize,
}

impl Utf8Stream {
    const fn new() -> Self {
        Self {
            acc: [0; 4],
            acc_len: 0,
            need: 0,
        }
    }

    fn feed_byte(&mut self, byte: u8) -> FeedResult {
        if self.acc_len == 0 {
            if byte < 0x80 {
                return FeedResult::Char(byte as char);
            }
            self.need = if byte & 0xE0 == 0xC0 {
                2
            } else if byte & 0xF0 == 0xE0 {
                3
            } else if byte & 0xF8 == 0xF0 {
                4
            } else {
                return FeedResult::Invalid;
            };
            self.acc[0] = byte;
            self.acc_len = 1;
            return FeedResult::Pending;
        }
        if byte & 0xC0 != 0x80 {
            return FeedResult::Invalid;
        }
        self.acc[self.acc_len] = byte;
        self.acc_len += 1;
        if self.acc_len < self.need {
            return FeedResult::Pending;
        }
        let sequence = [self.acc[0], self.acc[1], self.acc[2], self.acc[3]];
        let decoded = core::str::from_utf8(&sequence[..self.need])
            .ok()
            .and_then(|text| text.chars().next());
        self.acc_len = 0;
        match decoded {
            Some(ch) => FeedResult::Char(ch),
            None => FeedResult::Invalid,
        }
    }
}

struct FilePager {
    handle: OpenFile,
    decoder: Utf8Stream,
    line: String,
    width_px: i32,
    pending_spaces: u8,
    line_continuation: bool,
    input: [u8; FILE_CHUNK],
    input_pos: usize,
    input_len: usize,
    eof: bool,
    binary: bool,
    error: Option<FsError>,
    metrics: Metrics,
    max_px: i32,
}

impl FilePager {
    fn new(handle: OpenFile, metrics: Metrics, max_px: i32) -> Self {
        Self {
            handle,
            decoder: Utf8Stream::new(),
            line: String::new(),
            width_px: 0,
            pending_spaces: 0,
            line_continuation: false,
            input: [0; FILE_CHUNK],
            input_pos: 0,
            input_len: 0,
            eof: false,
            binary: false,
            error: None,
            metrics,
            max_px: max_px.max(1),
        }
    }

    fn size(&self) -> u64 {
        self.handle.size()
    }

    fn fill(&mut self, vfs: &VfsManager) -> bool {
        if self.input_pos < self.input_len {
            return true;
        }
        if self.eof {
            return false;
        }
        self.input_pos = 0;
        self.input_len = 0;
        match vfs.read_handle(&mut self.handle, &mut self.input) {
            Ok(0) => {
                self.eof = true;
                false
            }
            Ok(count) => {
                self.input_len = count;
                true
            }
            Err(err) => {
                self.error = Some(err);
                self.eof = true;
                false
            }
        }
    }

    fn flush_line(&mut self, page: &mut Vec<PageLine>, continuation: bool) {
        page.push(PageLine {
            text: core::mem::take(&mut self.line),
            color: theme::text(),
            continuation,
        });
        self.width_px = 0;
    }

    fn push_char(&mut self, ch: char, page: &mut Vec<PageLine>) {
        let advance = self.metrics.terminal_char_w(ch).max(0);
        if self.width_px + advance > self.max_px && !self.line.is_empty() {
            let continuation = self.line_continuation;
            self.flush_line(page, continuation);
            self.line_continuation = true;
        }
        self.line.push(ch);
        self.width_px += advance;
    }

    fn next_page(
        &mut self,
        vfs: &VfsManager,
        page: &mut Vec<PageLine>,
        page_len: usize,
    ) -> PagerState {
        while page.len() < page_len {
            if self.pending_spaces > 0 {
                self.pending_spaces -= 1;
                self.push_char(' ', page);
                continue;
            }
            if self.input_pos >= self.input_len && !self.fill(vfs) {
                break;
            }
            let byte = self.input[self.input_pos];
            self.input_pos += 1;
            match self.decoder.feed_byte(byte) {
                FeedResult::Pending => {}
                FeedResult::Invalid => {
                    self.binary = true;
                    break;
                }
                FeedResult::Char('\n') => {
                    let continuation = self.line_continuation;
                    self.flush_line(page, continuation);
                    self.line_continuation = false;
                    if page.len() >= page_len {
                        break;
                    }
                }
                FeedResult::Char('\r') => {}
                FeedResult::Char('\t') => self.pending_spaces = TAB_SPACES,
                FeedResult::Char(ch) if ch.is_control() => {
                    self.binary = true;
                    break;
                }
                FeedResult::Char(ch) => self.push_char(ch, page),
            }
        }
        if let Some(err) = self.error {
            return PagerState::Error(err);
        }
        if self.binary {
            return PagerState::Binary;
        }
        if self.eof && self.pending_spaces == 0 && self.input_pos >= self.input_len {
            if !self.line.is_empty() {
                if page.len() >= page_len {
                    return PagerState::Running;
                }
                let continuation = self.line_continuation;
                self.flush_line(page, continuation);
                self.line_continuation = false;
            }
            if page.len() < page_len {
                return PagerState::Eof;
            }
        }
        PagerState::Running
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TextKind {
    Log,
    Output,
}

struct TextPager {
    lines: Vec<PageLine>,
    next: usize,
    kind: TextKind,
}

impl TextPager {
    fn new(lines: Vec<(String, Rgb888)>, metrics: Metrics, max_px: i32, kind: TextKind) -> Self {
        let mut wrapped: Vec<PageLine> = Vec::new();
        for (line, color) in lines {
            for text in wrap_px(&line, max_px, &|ch| metrics.terminal_char_w(ch)) {
                wrapped.push(PageLine {
                    text,
                    color,
                    continuation: false,
                });
            }
        }
        Self {
            lines: wrapped,
            next: 0,
            kind,
        }
    }

    fn next_page(&mut self, page: &mut Vec<PageLine>, page_len: usize) -> PagerState {
        while page.len() < page_len {
            if self.next >= self.lines.len() {
                return PagerState::Eof;
            }
            page.push(self.lines[self.next].clone());
            self.next += 1;
        }
        PagerState::Running
    }

    fn all_text(&self) -> String {
        let mut text = clipboard::join_rows(
            self.lines
                .iter()
                .map(|line| (line.text.as_str(), line.continuation)),
        );
        if !self.lines.is_empty() {
            text.push('\n');
        }
        text
    }
}

enum PagerKind {
    File(FilePager),
    Text(TextPager),
}

pub struct Pager {
    kind: PagerKind,
}

impl Pager {
    pub fn file(handle: OpenFile, metrics: Metrics, max_px: i32) -> Self {
        Self {
            kind: PagerKind::File(FilePager::new(handle, metrics, max_px)),
        }
    }

    pub fn text(lines: Vec<String>, metrics: Metrics, max_px: i32) -> Self {
        let rows = lines.into_iter().map(|line| (line, theme::text())).collect();
        Self {
            kind: PagerKind::Text(TextPager::new(rows, metrics, max_px, TextKind::Log)),
        }
    }

    pub fn output(lines: Vec<(String, Rgb888)>, metrics: Metrics, max_px: i32) -> Self {
        Self {
            kind: PagerKind::Text(TextPager::new(lines, metrics, max_px, TextKind::Output)),
        }
    }

    pub fn is_log(&self) -> bool {
        matches!(&self.kind, PagerKind::Text(pager) if pager.kind == TextKind::Log)
    }

    pub fn is_output(&self) -> bool {
        matches!(&self.kind, PagerKind::Text(pager) if pager.kind == TextKind::Output)
    }

    pub fn size(&self) -> u64 {
        match &self.kind {
            PagerKind::File(pager) => pager.size(),
            PagerKind::Text(_) => 0,
        }
    }

    pub fn all_text(&self) -> Option<String> {
        match &self.kind {
            PagerKind::File(_) => None,
            PagerKind::Text(pager) => Some(pager.all_text()),
        }
    }

    pub fn next_page(
        &mut self,
        vfs: &VfsManager,
        page: &mut Vec<PageLine>,
        page_len: usize,
    ) -> PagerState {
        match &mut self.kind {
            PagerKind::File(pager) => pager.next_page(vfs, page, page_len),
            PagerKind::Text(pager) => pager.next_page(page, page_len),
        }
    }
}
