use alloc::string::String;
use alloc::vec::Vec;
use embedded_graphics::pixelcolor::Rgb888;
use crate::kernel::ui::Metrics;
use crate::kernel::utils::text::wrap_px;
use super::theme;

pub enum PagerState {
    Running,
    Eof,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TextKind {
    Log,
    Output,
}

struct TextPager {
    lines: Vec<(String, Rgb888)>,
    next: usize,
    kind: TextKind,
}

impl TextPager {
    fn new(lines: Vec<(String, Rgb888)>, metrics: Metrics, max_px: i32, kind: TextKind) -> Self {
        let mut wrapped: Vec<(String, Rgb888)> = Vec::new();
        for (line, color) in lines {
            for text in wrap_px(&line, max_px, &|ch| metrics.terminal_char_w(ch)) {
                wrapped.push((text, color));
            }
        }
        Self {
            lines: wrapped,
            next: 0,
            kind,
        }
    }

    fn next_page(&mut self, page: &mut Vec<(String, Rgb888)>, page_len: usize) -> PagerState {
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
        for (line, _) in &self.lines {
            text.push_str(line);
            text.push('\n');
        }
        text
    }
}

pub struct Pager {
    pager: TextPager,
}

impl Pager {
    pub fn text(lines: Vec<String>, metrics: Metrics, max_px: i32) -> Self {
        let rows = lines.into_iter().map(|line| (line, theme::text())).collect();
        Self {
            pager: TextPager::new(rows, metrics, max_px, TextKind::Log),
        }
    }

    pub fn output(lines: Vec<(String, Rgb888)>, metrics: Metrics, max_px: i32) -> Self {
        Self {
            pager: TextPager::new(lines, metrics, max_px, TextKind::Output),
        }
    }

    pub fn is_log(&self) -> bool {
        self.pager.kind == TextKind::Log
    }

    pub fn is_output(&self) -> bool {
        self.pager.kind == TextKind::Output
    }

    pub fn all_text(&self) -> String {
        self.pager.all_text()
    }

    pub fn next_page(
        &mut self,
        page: &mut Vec<(String, Rgb888)>,
        page_len: usize,
    ) -> PagerState {
        self.pager.next_page(page, page_len)
    }
}
