use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use embedded_graphics::pixelcolor::Rgb888;
use crate::kernel::fs::volume::FileReader;
use crate::kernel::fs::VfsManager;
use crate::kernel::ui::Metrics;
use crate::kernel::utils::text::wrap_px;
use super::theme;

pub enum PagerState {
    Running,
    Eof,
    Binary,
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

    fn feed_byte(&mut self, b: u8) -> FeedResult {
        if self.acc_len == 0 {
            if b < 0x80 {
                return FeedResult::Char(b as char);
            }
            self.need = if b & 0xE0 == 0xC0 {
                2
            } else if b & 0xF0 == 0xE0 {
                3
            } else if b & 0xF8 == 0xF0 {
                4
            } else {
                return FeedResult::Invalid;
            };
            self.acc[0] = b;
            self.acc_len = 1;
            return FeedResult::Pending;
        }

        if b & 0xC0 != 0x80 {
            return FeedResult::Invalid;
        }
        self.acc[self.acc_len] = b;
        self.acc_len += 1;

        if self.acc_len < self.need {
            return FeedResult::Pending;
        }

        let seq = [self.acc[0], self.acc[1], self.acc[2], self.acc[3]];
        self.acc_len = 0;
        match core::str::from_utf8(&seq[..self.need]) {
            Ok(s) => match s.chars().next() {
                Some(ch) => FeedResult::Char(ch),
                None => FeedResult::Invalid,
            },
            Err(_) => FeedResult::Invalid,
        }
    }
}

struct FilePager {
    reader: Box<dyn FileReader>,
    decoder: Utf8Stream,
    line: String,
    eof: bool,
    binary: bool,
    metrics: Metrics,
    max_px: i32,
}

struct TextPager {
    header: Vec<(String, Rgb888)>,
    lines: Vec<(String, Rgb888)>,
    next: usize,
    size: u32,
    kind: TextKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TextKind {
    Log,
    Output,
    Listing,
}

impl TextPager {
    fn new(lines: Vec<(String, Rgb888)>, metrics: Metrics, max_px: i32, kind: TextKind) -> Self {
        let mut wrapped: Vec<(String, Rgb888)> = Vec::new();
        for (line, color) in lines {
            for text in wrap_px(&line, max_px, &|ch| metrics.terminal_char_w(ch)) {
                wrapped.push((text, color));
            }
        }
        Self::with_lines(wrapped, kind)
    }

    fn listing(header: Vec<(String, Rgb888)>, lines: Vec<(String, Rgb888)>) -> Self {
        let mut pager = Self::with_lines(lines, TextKind::Listing);
        pager.header = header;
        pager
    }

    fn with_lines(lines: Vec<(String, Rgb888)>, kind: TextKind) -> Self {
        let size = lines
            .iter()
            .map(|(line, _)| line.len() + 1)
            .sum::<usize>()
            .min(u32::MAX as usize) as u32;
        Self {
            header: Vec::new(),
            lines,
            next: 0,
            size,
            kind,
        }
    }

    fn size(&self) -> u32 {
        self.size
    }

    fn next_page(&mut self, page: &mut Vec<(String, Rgb888)>, page_len: usize) -> PagerState {
        if self.kind == TextKind::Listing {
            page.extend(self.header.iter().cloned());
        }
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
        let mut text = String::new();
        for (line, _) in self.header.iter().chain(self.lines.iter()) {
            text.push_str(line);
            text.push('\n');
        }
        text
    }
}

pub struct Pager {
    kind: PagerKind,
}

enum PagerKind {
    File(FilePager),
    Text(TextPager),
}

impl Pager {
    pub fn file(reader: Box<dyn FileReader>, metrics: Metrics, max_px: i32) -> Self {
        Self {
            kind: PagerKind::File(FilePager::new(reader, metrics, max_px)),
        }
    }

    pub fn text(lines: Vec<String>, metrics: Metrics, max_px: i32) -> Self {
        let rows = lines.into_iter().map(|line| (line, theme::TEXT)).collect();
        Self {
            kind: PagerKind::Text(TextPager::new(rows, metrics, max_px, TextKind::Log)),
        }
    }

    pub fn output(lines: Vec<(String, Rgb888)>, metrics: Metrics, max_px: i32) -> Self {
        Self {
            kind: PagerKind::Text(TextPager::new(lines, metrics, max_px, TextKind::Output)),
        }
    }

    pub fn listing(header: Vec<(String, Rgb888)>, lines: Vec<(String, Rgb888)>) -> Self {
        Self {
            kind: PagerKind::Text(TextPager::listing(header, lines)),
        }
    }

    pub fn is_log(&self) -> bool {
        matches!(&self.kind, PagerKind::Text(pager) if pager.kind == TextKind::Log)
    }

    pub fn is_output(&self) -> bool {
        matches!(&self.kind, PagerKind::Text(pager) if pager.kind == TextKind::Output)
    }

    pub fn is_listing(&self) -> bool {
        matches!(&self.kind, PagerKind::Text(pager) if pager.kind == TextKind::Listing)
    }

    pub fn size(&self) -> u32 {
        match &self.kind {
            PagerKind::File(pager) => pager.size(),
            PagerKind::Text(pager) => pager.size(),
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
        page: &mut Vec<(String, Rgb888)>,
        page_len: usize,
    ) -> PagerState {
        match &mut self.kind {
            PagerKind::File(pager) => pager.next_page(vfs, page, page_len),
            PagerKind::Text(pager) => pager.next_page(page, page_len),
        }
    }
}

impl FilePager {
    fn new(reader: Box<dyn FileReader>, metrics: Metrics, max_px: i32) -> Self {
        Self {
            reader,
            decoder: Utf8Stream::new(),
            line: String::new(),
            eof: false,
            binary: false,
            metrics,
            max_px: max_px.max(1),
        }
    }

    fn size(&self) -> u32 {
        self.reader.size().min(u32::MAX as u64) as u32
    }

    fn next_page(
        &mut self,
        vfs: &VfsManager,
        page: &mut Vec<(String, Rgb888)>,
        page_len: usize,
    ) -> PagerState {
        let mut sector = [0u8; 512];

        while page.len() < page_len && !self.eof && !self.binary {
            match vfs.read_next(&mut *self.reader, &mut sector) {
                Ok(0) => {
                    self.eof = true;
                }
                Ok(n) => {
                    let mut sink = LineSink {
                        line: core::mem::take(&mut self.line),
                        lines: page,
                        metrics: self.metrics,
                        max_px: self.max_px,
                        width_px: 0,
                    };
                    for &b in &sector[..n] {
                        match self.decoder.feed_byte(b) {
                            FeedResult::Pending => {}
                            FeedResult::Char(ch) => {
                                if !sink.push_char(ch) {
                                    self.binary = true;
                                    break;
                                }
                            }
                            FeedResult::Invalid => {
                                self.binary = true;
                                break;
                            }
                        }
                        if self.binary {
                            break;
                        }
                    }
                    self.line = sink.line;
                }
                Err(_) => {
                    self.eof = true;
                }
            }
        }

        if self.binary {
            return PagerState::Binary;
        }

        if self.eof {
            if !self.line.is_empty() {
                page.push((core::mem::take(&mut self.line), theme::TEXT));
            }
            return PagerState::Eof;
        }

        PagerState::Running
    }
}

struct LineSink<'a> {
    line: String,
    lines: &'a mut Vec<(String, Rgb888)>,
    metrics: Metrics,
    max_px: i32,
    width_px: i32,
}

impl LineSink<'_> {
    fn push_char(&mut self, ch: char) -> bool {
        match ch {
            '\n' => {
                self.lines
                    .push((core::mem::take(&mut self.line), theme::TEXT));
                self.width_px = 0;
                true
            }
            '\r' => true,
            '\t' => {
                for _ in 0..4 {
                    self.push_char(' ');
                }
                true
            }
            c if (c as u32) < 0x20 => false,
            c => {
                let advance = self.metrics.terminal_char_w(c).max(0);
                if self.width_px + advance > self.max_px && !self.line.is_empty() {
                    self.lines
                        .push((core::mem::take(&mut self.line), theme::TEXT));
                    self.width_px = 0;
                }
                self.line.push(c);
                self.width_px += advance;
                true
            }
        }
    }
}
