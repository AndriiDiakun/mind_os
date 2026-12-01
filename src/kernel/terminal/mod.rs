pub mod chip_layout;
pub mod commands;
pub mod dashboard;
pub mod editor;
pub mod line_edit;
pub mod listing;
pub mod pager;
pub mod storage_view;
pub mod theme;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use embedded_graphics::geometry::{OriginDimensions, Point};
use embedded_graphics::pixelcolor::Rgb888;
use embedded_graphics::text::Text;
use embedded_graphics::Drawable;
use u8g2_fonts::fonts::{u8g2_font_10x20_t_cyrillic, u8g2_font_9x15_t_cyrillic};
use u8g2_fonts::{FontRenderer, U8g2TextStyle};
use crate::kernel::drivers::cpu::CpuInfo;
use crate::kernel::drivers::keys::Key;
use crate::kernel::fs::entry::FsEntry;
use crate::kernel::fs::{err_text, VfsManager};
use crate::kernel::ui::Metrics;
use crate::kernel::utils::i18n::{current_lang, set_lang, tr, Lang, Msg};
use crate::kernel::utils::math::format_size;
use crate::kernel::utils::text::wrap_px;
use crate::kernel::utils::timer::uptime_ms;
use crate::kernel::BootInfo;
use commands::{execute_command, CommandOutput};
use chip_layout::{ChipAction, Hover, Layout, Rect};
use dashboard::{Menu, MenuAction, MenuItem, MenuKind, PROMPT};
use editor::{Editor, EditorError};
use pager::{Pager, PagerState};

const INPUT_LIMIT: usize = 512;
const REPEAT_GAP_MS: u64 = 250;
const REPEAT_DELAY_MS: u64 = 1000;
const REPEAT_RAMP_MS: u64 = 400;
const REPEAT_MAX_STEP: usize = 24;

pub fn body_top(ui: Metrics) -> i32 {
    ui.scale(92)
}

pub fn prompt_baseline(ui: Metrics, screen_h: i32) -> i32 {
    screen_h - ui.scale(30)
}

pub fn capacity_for(ui: Metrics, screen_h: i32) -> usize {
    let top = body_top(ui);
    let bottom = prompt_baseline(ui, screen_h) - ui.line_height() - 2;
    (((bottom - top) / ui.line_height()).max(4)) as usize
}

fn count_digits(mut value: usize) -> usize {
    let mut digits = 1;
    while value >= 10 {
        value /= 10;
        digits += 1;
    }
    digits
}

pub struct TerminalLine {
    pub text: String,
    pub color: Rgb888,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Selection {
    anchor: (usize, usize),
    focus: (usize, usize),
}

const INPUT_HISTORY_LIMIT: usize = 5;

#[derive(Default)]
pub struct TerminalDirty {
    pub full: bool,
    pub lines_from: Option<usize>,
    pub input: bool,
    pub header: bool,
    pub chips: Option<Rect>,
    pub menu: Option<Rect>,
    pub editor: Option<Rect>,
}

pub struct KernelTerminal {
    history: Vec<TerminalLine>,
    input: String,
    cursor: usize,
    input_history: Vec<String>,
    history_pos: Option<usize>,
    draft: String,
    capacity: usize,
    pager: Option<Pager>,
    auto_pager: bool,
    dirty: TerminalDirty,
    metrics: Metrics,
    screen_w: i32,
    text_px: i32,
    selection: Option<Selection>,
    clipboard: String,
    last_output: Vec<String>,
    left_down: bool,
    selecting: bool,
    backspace_hold_ms: u64,
    backspace_last_ms: u64,
    menu: Option<Menu>,
    hover: Option<Hover>,
    layout: Layout,
    layout_key: (i32, i32, Lang),
    screen_h: i32,
    editor: Option<Editor>,
    editor_notice: Option<(String, Rgb888)>,
    editor_esc_pending: bool,
}

impl KernelTerminal {
    pub fn new(capacity: usize, metrics: Metrics, screen_w: i32, screen_h: i32) -> Self {
        let text_px = (screen_w - 2 * metrics.scale(40)).max(8);
        let layout = dashboard::layout(metrics, screen_w, screen_h);
        Self {
            history: Vec::new(),
            input: String::new(),
            cursor: 0,
            input_history: Vec::new(),
            history_pos: None,
            draft: String::new(),
            capacity: capacity.max(1),
            pager: None,
            auto_pager: false,
            dirty: TerminalDirty {
                full: true,
                ..TerminalDirty::default()
            },
            metrics,
            screen_w,
            text_px,
            selection: None,
            clipboard: String::new(),
            last_output: Vec::new(),
            left_down: false,
            selecting: false,
            backspace_hold_ms: 0,
            backspace_last_ms: 0,
            menu: None,
            hover: None,
            layout,
            layout_key: (screen_w, screen_h, current_lang()),
            screen_h,
            editor: None,
            editor_notice: None,
            editor_esc_pending: false,
        }
    }

    pub fn take_dirty(&mut self) -> TerminalDirty {
        core::mem::take(&mut self.dirty)
    }

    fn ensure_layout(&mut self, screen_h: i32) {
        let key = (self.screen_w, screen_h, current_lang());
        if key != self.layout_key {
            self.layout = dashboard::layout(self.metrics, self.screen_w, screen_h);
            self.layout_key = key;
        }
    }

    fn mark_hover(&mut self, old: Option<Hover>, new: Option<Hover>) {
        self.hover = new;
        for hover in [old, new].into_iter().flatten() {
            match hover {
                Hover::Home => self.dirty.header = true,
                Hover::Chip(index) => {
                    if let Some(region) = self.layout.chip_region(index) {
                        self.dirty.chips = Some(match self.dirty.chips {
                            Some(previous) => previous.union(&region),
                            None => region,
                        });
                    }
                }
            }
        }
    }

    fn mark_menu_hover(&mut self, old: Option<usize>, new: Option<usize>) {
        for index in [old, new].into_iter().flatten() {
            if let Some(region) = self.menu_row_region(index) {
                self.dirty.menu = Some(match self.dirty.menu {
                    Some(previous) => previous.union(&region),
                    None => region,
                });
            }
        }
    }

    fn menu_row_region(&self, index: usize) -> Option<Rect> {
        let menu = self.menu.as_ref()?;
        let chip = self.layout.chips.get(menu.chip_index)?;
        let rect = dashboard::menu_rect(self.metrics, self.screen_w, chip, &menu.items);
        Some(dashboard::menu_row_rect(self.metrics, &rect, index))
    }

    pub fn dashboard_visible(&self) -> bool {
        self.editor.is_none() && self.history.is_empty() && self.pager.is_none()
    }

    pub fn invalidate(&mut self) {
        self.dirty.full = true;
    }

    pub fn push_line(&mut self, text: String, color: Rgb888) {
        let rows = wrap_px(&text, self.text_px, &|ch| self.metrics.terminal_char_w(ch));
        for row in rows {
            self.push_row(row, color);
        }
    }

    fn push_row(&mut self, text: String, color: Rgb888) {
        let index = self.history.len();
        while self.history.len() >= self.capacity {
            self.history.remove(0);
            self.selection = None;
            self.dirty.full = true;
        }
        self.history.push(TerminalLine { text, color });
        if !self.dirty.full {
            self.dirty.lines_from = Some(self.dirty.lines_from.unwrap_or(index).min(index));
        }
    }

    pub fn clear(&mut self) {
        self.history.clear();
        self.selection = None;
        self.left_down = false;
        self.selecting = false;
        self.menu = None;
        self.editor = None;
        self.editor_notice = None;
        self.editor_esc_pending = false;
        self.dirty = TerminalDirty {
            full: true,
            ..TerminalDirty::default()
        };
    }

    pub fn close_menu(&mut self) {
        if self.menu.take().is_some() {
            self.dirty.full = true;
        }
    }

    fn open_menu(&mut self, chip_index: usize, kind: MenuKind, vfs: &VfsManager) {
        let mut items = Vec::new();
        match kind {
            MenuKind::Drives => {
                let active = vfs.current_drive().map(|drive| drive.id());
                for drive in vfs.drives().iter().filter(|drive| drive.is_online()) {
                    let mut label = String::new();
                    label.push((b'A' + (drive.id() % 26)) as char);
                    label.push_str(": ");
                    label.push_str(drive.model());
                    items.push(MenuItem {
                        label,
                        action: MenuAction::Drive(drive.id()),
                        active: Some(drive.id()) == active,
                    });
                }
                if items.is_empty() {
                    self.push_line(String::from(tr(Msg::NoDrivesDetected)), theme::RED);
                    return;
                }
            }
            MenuKind::Lang => {
                let current = current_lang();
                items.push(MenuItem {
                    label: String::from("English"),
                    action: MenuAction::Lang(Lang::En),
                    active: current == Lang::En,
                });
                items.push(MenuItem {
                    label: String::from("Українська"),
                    action: MenuAction::Lang(Lang::Uk),
                    active: current == Lang::Uk,
                });
            }
        }
        self.menu = Some(Menu {
            kind,
            chip_index,
            items,
            hover: None,
        });
        self.dirty.full = true;
    }

    fn toggle_menu(&mut self, chip_index: usize, kind: MenuKind, vfs: &VfsManager) {
        let same = self
            .menu
            .as_ref()
            .map_or(false, |menu| menu.kind == kind && menu.chip_index == chip_index);
        if same {
            self.close_menu();
        } else {
            self.open_menu(chip_index, kind, vfs);
        }
    }

    fn apply_menu(&mut self, action: MenuAction, vfs: &mut VfsManager) {
        match action {
            MenuAction::Drive(id) => {
                if let Err(err) = vfs.switch_drive(id) {
                    self.push_line(String::from(err_text(err)), theme::RED);
                }
            }
            MenuAction::Lang(lang) => set_lang(lang),
        }
        self.dirty.full = true;
    }

    pub fn handle_key(
        &mut self,
        key: Key,
        cpu_info: &CpuInfo,
        boot_info: &BootInfo,
        vfs: &mut VfsManager,
    ) {
        if self.editor.is_some() {
            self.handle_editor_key(key, vfs);
            return;
        }
        if self.pager.is_some() {
            self.handle_pager_key(key, vfs);
            return;
        }
        self.close_menu();

        match key {
            Key::Backspace => self.backspace(uptime_ms()),
            Key::Enter => {
                self.dirty.input = true;
                let entered = core::mem::take(&mut self.input);
                self.cursor = 0;
                self.record_history(&entered);
                self.history_pos = None;
                self.draft.clear();
                self.enter(entered, cpu_info, boot_info, vfs);
            }
            Key::Char(c) if !c.is_control() => {
                if line_edit::insert(&mut self.input, &mut self.cursor, c, INPUT_LIMIT) {
                    self.dirty.input = true;
                }
            }
            Key::Left => {
                let next = line_edit::prev_boundary(&self.input, self.cursor);
                if next != self.cursor {
                    self.cursor = next;
                    self.dirty.input = true;
                }
            }
            Key::Right => {
                let next = line_edit::next_boundary(&self.input, self.cursor);
                if next != self.cursor {
                    self.cursor = next;
                    self.dirty.input = true;
                }
            }
            Key::Home => {
                if self.cursor != 0 {
                    self.cursor = 0;
                    self.dirty.input = true;
                }
            }
            Key::End => {
                if self.cursor != self.input.len() {
                    self.cursor = self.input.len();
                    self.dirty.input = true;
                }
            }
            Key::Delete => {
                if line_edit::delete(&mut self.input, &mut self.cursor) {
                    self.dirty.input = true;
                }
            }
            Key::Up => {
                self.history_previous();
                self.dirty.input = true;
            }
            Key::Down => {
                self.history_next();
                self.dirty.input = true;
            }
            Key::Copy => self.copy_or_last(),
            Key::Paste => self.paste(),
            Key::Escape | Key::Tab | Key::Save | Key::Layout | Key::Char(_) => {}
        }
    }

    fn open_editor(&mut self, path: String, content: Vec<u8>) {
        match Editor::from_bytes(path, &content) {
            Ok(mut editor) => {
                let rows = self.editor_rows();
                editor.ensure_visible(rows);
                self.editor = Some(editor);
                self.editor_notice = None;
                self.editor_esc_pending = false;
                self.menu = None;
                let hover = self.hover;
                self.mark_hover(hover, None);
                self.dirty.full = true;
            }
            Err(EditorError::TooLarge) => {
                self.push_line(String::from(tr(Msg::EditorTooLarge)), theme::RED);
            }
            Err(EditorError::Binary) => {
                self.push_line(String::from(tr(Msg::EditorBinary)), theme::RED);
            }
        }
    }

    fn handle_editor_key(&mut self, key: Key, vfs: &mut VfsManager) {
        if key == Key::Save {
            self.save_editor(vfs);
            return;
        }
        let modified = self.editor.as_ref().map_or(false, |editor| editor.modified());
        if key == Key::Escape {
            if modified && !self.editor_esc_pending {
                self.editor_esc_pending = true;
                self.editor_notice = Some((String::from(tr(Msg::EditorUnsaved)), theme::LAVENDER));
                let region = self.editor_status_rect();
                self.mark_editor(region);
                return;
            }
            self.editor = None;
            self.editor_notice = None;
            self.editor_esc_pending = false;
            self.dirty.full = true;
            return;
        }
        self.editor_esc_pending = false;
        self.editor_notice = None;
        let rows = self.editor_rows();
        let clipboard = self.clipboard.clone();
        let outcome = {
            let Some(editor) = self.editor.as_mut() else {
                return;
            };
            let before_row = editor.row();
            let before_lines = editor.line_count();
            let mut notice = None;
            match key {
                Key::Char(ch) => {
                    editor.insert_char(ch);
                }
                Key::Enter => {
                    editor.newline();
                }
                Key::Tab => {
                    editor.insert_spaces(4);
                }
                Key::Backspace => {
                    editor.backspace();
                }
                Key::Delete => {
                    editor.delete();
                }
                Key::Left => {
                    editor.left();
                }
                Key::Right => {
                    editor.right();
                }
                Key::Up => {
                    editor.up();
                }
                Key::Down => {
                    editor.down();
                }
                Key::Home => {
                    editor.home();
                }
                Key::End => {
                    editor.end();
                }
                Key::Paste => {
                    if !clipboard.is_empty() {
                        editor.insert_text(&clipboard);
                    }
                }
                Key::Copy => {
                    let row = editor.row();
                    let mut copied = String::from(editor.line(row));
                    if row + 1 < editor.line_count() {
                        copied.push('\n');
                    }
                    self.clipboard = copied;
                    notice = Some(tr(Msg::EditorCopied));
                }
                Key::Escape | Key::Save | Key::Layout => {}
            }
            let structural = editor.line_count() != before_lines;
            let scrolled = editor.ensure_visible(rows);
            (before_row, editor.row(), structural, scrolled, notice)
        };
        let (before_row, after_row, structural, scrolled, notice) = outcome;
        if let Some(text) = notice {
            self.editor_notice = Some((String::from(text), theme::TEAL));
        }
        if structural {
            let region = self.editor_body_rect();
            self.mark_editor(region);
        } else if scrolled {
            let region = self.editor_body_rect();
            self.mark_editor(region);
        } else {
            let region = self.editor_row_rect(before_row);
            self.mark_editor(region);
            let region = self.editor_row_rect(after_row);
            self.mark_editor(region);
        }
        let region = self.editor_status_rect();
        self.mark_editor(region);
    }

    fn save_editor(&mut self, vfs: &mut VfsManager) {
        let Some(editor) = self.editor.as_ref() else {
            return;
        };
        let path = String::from(editor.path());
        let data = editor.to_bytes();
        match vfs.write_file(&path, &data) {
            Ok(()) => {
                if let Some(editor) = self.editor.as_mut() {
                    editor.mark_saved();
                }
                let mut msg = String::from(tr(Msg::EditorSavedPrefix));
                msg.push_str(&path);
                self.editor_notice = Some((msg, theme::GREEN));
            }
            Err(err) => {
                self.editor_notice = Some((String::from(err_text(err)), theme::RED));
            }
        }
        self.editor_esc_pending = false;
        let region = self.editor_status_rect();
        self.mark_editor(region);
    }

    fn editor_band_top(&self) -> i32 {
        let (ascent, _) = self.glyph_ascent_descent();
        body_top(self.metrics) - ascent - 1
    }

    fn editor_status_top(&self) -> i32 {
        let (band_y, _) = self.glyph_band(prompt_baseline(self.metrics, self.screen_h));
        band_y
    }

    fn editor_rows(&self) -> usize {
        let line_height = self.metrics.line_height().max(1);
        (((self.editor_status_top() - self.editor_band_top()) / line_height).max(1)) as usize
    }

    fn editor_text_x(&self) -> i32 {
        let digits = self
            .editor
            .as_ref()
            .map_or(1, |editor| count_digits(editor.line_count()));
        self.left_x() + (digits as i32 + 1) * self.metrics.terminal_char_w('0')
    }

    fn editor_body_rect(&self) -> Rect {
        let top = self.editor_band_top();
        Rect::new(0, top, self.screen_w, (self.editor_status_top() - top).max(0))
    }

    fn editor_status_rect(&self) -> Rect {
        let top = self.editor_status_top();
        Rect::new(0, top, self.screen_w, (self.screen_h - top).max(0))
    }

    fn editor_row_rect(&self, row: usize) -> Rect {
        let Some(editor) = self.editor.as_ref() else {
            return Rect::new(0, 0, 0, 0);
        };
        let line_height = self.metrics.line_height().max(1);
        let scroll = editor.scroll();
        if row < scroll || row >= scroll + self.editor_rows() {
            return Rect::new(0, 0, 0, 0);
        }
        let top = self.editor_band_top() + (row - scroll) as i32 * line_height;
        Rect::new(0, top, self.screen_w, line_height)
    }

    fn editor_row_at(&self, y: i32) -> usize {
        let Some(editor) = self.editor.as_ref() else {
            return 0;
        };
        let line_height = self.metrics.line_height().max(1);
        let offset = (y - self.editor_band_top()).max(0) / line_height;
        let row = editor.scroll() + offset as usize;
        row.min(editor.line_count().saturating_sub(1))
    }

    fn mark_editor(&mut self, region: Rect) {
        if region.w <= 0 || region.h <= 0 {
            return;
        }
        self.dirty.editor = Some(match self.dirty.editor {
            Some(previous) => previous.union(&region),
            None => region,
        });
    }

    fn backspace(&mut self, now: u64) {
        let gap = now.saturating_sub(self.backspace_last_ms);
        self.backspace_hold_ms = if gap > REPEAT_GAP_MS {
            0
        } else {
            self.backspace_hold_ms.saturating_add(gap)
        };
        self.backspace_last_ms = now;
        let step = if self.backspace_hold_ms < REPEAT_DELAY_MS {
            1
        } else {
            (1 + ((self.backspace_hold_ms - REPEAT_DELAY_MS) / REPEAT_RAMP_MS) as usize)
                .min(REPEAT_MAX_STEP)
        };
        let mut removed = false;
        for _ in 0..step {
            if !line_edit::backspace(&mut self.input, &mut self.cursor) {
                break;
            }
            removed = true;
        }
        if removed {
            self.dirty.input = true;
        }
    }

    fn record_history(&mut self, entered: &str) {
        let text = String::from(entered);
        if text.trim().is_empty() || self.input_history.last() == Some(&text) {
            return;
        }
        while self.input_history.len() >= INPUT_HISTORY_LIMIT {
            self.input_history.remove(0);
        }
        self.input_history.push(text);
    }

    fn history_previous(&mut self) {
        if self.input_history.is_empty() {
            return;
        }
        match self.history_pos {
            None => {
                self.draft = self.input.clone();
                let pos = self.input_history.len() - 1;
                self.input = self.input_history[pos].clone();
                self.cursor = self.input.len();
                self.history_pos = Some(pos);
            }
            Some(pos) if pos > 0 => {
                self.input = self.input_history[pos - 1].clone();
                self.cursor = self.input.len();
                self.history_pos = Some(pos - 1);
            }
            Some(_) => {}
        }
    }

    fn history_next(&mut self) {
        let len = self.input_history.len();
        match self.history_pos {
            Some(pos) if pos + 1 < len => {
                self.input = self.input_history[pos + 1].clone();
                self.cursor = self.input.len();
                self.history_pos = Some(pos + 1);
            }
            Some(_) => {
                self.input = self.draft.clone();
                self.cursor = self.input.len();
                self.history_pos = None;
            }
            None => {}
        }
    }

    fn enter(
        &mut self,
        entered: String,
        cpu_info: &CpuInfo,
        boot_info: &BootInfo,
        vfs: &mut VfsManager,
    ) {
        self.cursor = 0;
        if self.history.is_empty() {
            self.dirty.full = true;
        }
        self.push_line(String::new(), theme::TEXT);
        let mut cmd_line = String::from(PROMPT);
        cmd_line.push_str(&entered);
        self.push_line(cmd_line, theme::TEAL);
        self.push_line(String::new(), theme::TEXT);

        self.last_output.clear();
        match execute_command(&entered, cpu_info, boot_info, vfs) {
            CommandOutput::Single(text, color) => {
                self.last_output.push(text.clone());
                self.push_line(text, color)
            }
            CommandOutput::Multiple(lines) => {
                self.last_output
                    .extend(lines.iter().map(|(text, _)| text.clone()));
                self.emit_output(lines, vfs)
            }
            CommandOutput::DirListing { title, entries } => {
                let (header, rows) = self.render_listing(title, entries);
                self.last_output
                    .extend(header.iter().chain(rows.iter()).map(|(text, _)| text.clone()));
                self.emit_listing(header, rows, vfs);
            }
            CommandOutput::Clear => {
                self.last_output.clear();
                self.clear()
            }
            CommandOutput::StartPager { reader } => {
                if reader.size() == 0 {
                    let msg = String::from(tr(Msg::EmptyFile));
                    self.last_output.push(msg.clone());
                    self.push_line(msg, theme::OVERLAY);
                } else {
                    let mut header = String::from(tr(Msg::CatHeaderPrefix));
                    header.push_str(reader.name());
                    header.push_str(" (");
                    header.push_str(&format_size(reader.size()));
                    header.push(')');
                    self.last_output.push(header.clone());
                    self.push_line(header, theme::MAUVE);

                    let pager = Pager::file(reader, self.metrics, self.text_px);
                    self.pager = Some(pager);
                    self.dirty.full = true;
                    self.fill_pager_page(vfs);
                }
            }
            CommandOutput::StartLogPager { lines } => {
                self.last_output = lines.clone();
                self.start_log_pager(lines, vfs, false);
            }
            CommandOutput::StartEditor { path, content } => {
                self.last_output.clear();
                self.open_editor(path, content);
            }
        }
    }

    pub fn auto_pager_active(&self) -> bool {
        self.pager.is_some() && self.auto_pager
    }

    fn render_listing(
        &self,
        title: String,
        entries: Vec<FsEntry>,
    ) -> (Vec<(String, Rgb888)>, Vec<(String, Rgb888)>) {
        let mut header = Vec::new();
        for line in wrap_px(&title, self.text_px, &|ch| self.metrics.terminal_char_w(ch)) {
            header.push((line, theme::MAUVE));
        }
        if entries.is_empty() {
            let empty = String::from(tr(Msg::EmptyDir));
            return (header, vec![(empty, theme::OVERLAY)]);
        }
        let char_px = self
            .metrics
            .terminal_char_w('M')
            .max(self.metrics.terminal_char_w('Ш'))
            .max(1);
        let total_chars = (self.text_px / char_px).max(1) as usize;
        let sizes: Vec<String> = entries
            .iter()
            .map(|entry| {
                if entry.is_dir {
                    String::new()
                } else {
                    format_size(entry.size)
                }
            })
            .collect();
        let items: Vec<listing::Item<'_>> = entries
            .iter()
            .zip(sizes.iter())
            .map(|(entry, size)| listing::Item {
                name: &entry.name,
                is_dir: entry.is_dir,
                size: size.as_str(),
            })
            .collect();
        let mut rows = Vec::new();
        for (text, kind) in listing::layout(&items, total_chars) {
            let color = match kind {
                listing::RowKind::Dir => theme::TEAL,
                listing::RowKind::File => theme::TEXT,
            };
            rows.push((text, color));
        }
        (header, rows)
    }

    fn emit_listing(
        &mut self,
        header: Vec<(String, Rgb888)>,
        rows: Vec<(String, Rgb888)>,
        vfs: &VfsManager,
    ) {
        let needed = header.len() + rows.len();
        let available = self.capacity.saturating_sub(self.history.len());
        if needed <= available {
            for (text, color) in header.into_iter().chain(rows) {
                self.push_row(text, color);
            }
            return;
        }
        self.pager = Some(Pager::listing(header, rows));
        self.auto_pager = false;
        self.dirty.full = true;
        self.fill_pager_page(vfs);
    }

    fn emit_output(&mut self, rows: Vec<(String, Rgb888)>, vfs: &VfsManager) {
        let needed: usize = rows
            .iter()
            .map(|(text, _)| {
                wrap_px(text, self.text_px, &|ch| self.metrics.terminal_char_w(ch)).len()
            })
            .sum();
        let available = self.capacity.saturating_sub(self.history.len());
        if needed <= available {
            for (text, color) in rows {
                self.push_line(text, color);
            }
            return;
        }
        self.pager = Some(Pager::output(rows, self.metrics, self.text_px));
        self.auto_pager = false;
        self.dirty.full = true;
        self.fill_pager_page(vfs);
    }

    pub fn advance_pager(&mut self, vfs: &VfsManager) {
        self.fill_pager_page(vfs);
    }

    pub fn start_log_pager(&mut self, lines: Vec<String>, vfs: &VfsManager, auto: bool) {
        self.push_line(String::from(tr(Msg::LogTitle)), theme::MAUVE);
        self.selection = None;
        self.pager = Some(Pager::text(lines, self.metrics, self.text_px));
        self.auto_pager = auto;
        self.dirty.full = true;
        self.fill_pager_page(vfs);
    }

    fn handle_pager_key(&mut self, key: Key, vfs: &VfsManager) {
        self.auto_pager = false;
        match key {
            Key::Char('q') | Key::Char('Q') | Key::Escape => {
                self.pager = None;
                self.dirty.full = true;
                self.push_line(String::new(), theme::TEXT);
                self.push_line(String::from(tr(Msg::PagerQuit)), theme::OVERLAY);
            }
            Key::Copy => self.copy_pager(),
            Key::Save | Key::Layout | Key::Paste => {}
            _ => self.fill_pager_page(vfs),
        }
    }

    fn fill_pager_page(&mut self, vfs: &VfsManager) {
        if self.pager.is_none() {
            return;
        }

        let clear_first = self
            .pager
            .as_ref()
            .map(|pager| pager.is_listing() || pager.is_output())
            .unwrap_or(false);
        if clear_first {
            self.clear();
        }

        let page_len = self.capacity.saturating_sub(2);
        let mut page: Vec<(String, Rgb888)> = Vec::new();
        let state = match self.pager.as_mut() {
            Some(pager) => pager.next_page(vfs, &mut page, page_len),
            None => return,
        };

        let listing = self
            .pager
            .as_ref()
            .map(|pager| pager.is_listing())
            .unwrap_or(false);
        for (text, color) in page {
            if listing {
                self.push_row(text, color);
            } else {
                self.push_line(text, color);
            }
        }

        match state {
            PagerState::Running => {}
            PagerState::Eof => {
                let end = match self.pager.as_ref() {
                    Some(pager) if pager.is_listing() => tr(Msg::ListingEnd),
                    Some(pager) if pager.is_log() => tr(Msg::LogEnd),
                    Some(pager) if pager.is_output() => tr(Msg::OutputEnd),
                    _ => tr(Msg::PagerEnd),
                };
                self.pager = None;
                self.auto_pager = false;
                self.dirty.full = true;
                self.push_line(String::new(), theme::TEXT);
                self.push_line(String::from(end), theme::OVERLAY);
            }
            PagerState::Binary => {
                let size = self
                    .pager
                    .as_ref()
                    .map(|p| p.size())
                    .unwrap_or(0);
                self.pager = None;
                self.auto_pager = false;
                self.dirty.full = true;
                let mut msg = String::from(tr(Msg::BinaryPrefix));
                msg.push_str(&format_size(size as u64));
                self.push_line(String::new(), theme::TEXT);
                self.push_line(msg, theme::LAVENDER);
            }
        }
    }

    pub fn pointer(
        &mut self,
        x: i32,
        y: i32,
        buttons: u8,
        screen_h: i32,
        cpu_info: &CpuInfo,
        boot_info: &BootInfo,
        vfs: &mut VfsManager,
    ) {
        if self.pager.is_some() {
            if self.hover.take().is_some() {
                self.dirty.header = true;
                self.dirty.chips = self.layout.band();
            }
            return;
        }
        if self.editor.is_some() {
            self.pointer_editor(x, y, buttons);
            return;
        }
        self.ensure_layout(screen_h);
        let hover = self.layout.hover_at(self.dashboard_visible(), x, y);
        if hover != self.hover {
            self.mark_hover(self.hover, hover);
        }
        if self.dashboard_visible() && self.menu.is_some() {
            let hover = self.menu.as_ref().and_then(|menu| {
                let chip = self.layout.chips.get(menu.chip_index)?;
                let rect = dashboard::menu_rect(self.metrics, self.screen_w, chip, &menu.items);
                dashboard::menu_item_at(&rect, x, y, menu.items.len())
            });
            let previous = self.menu.as_ref().and_then(|menu| menu.hover);
            if previous != hover {
                if let Some(menu) = &mut self.menu {
                    menu.hover = hover;
                }
                self.mark_menu_hover(previous, hover);
            }
        }

        let left = buttons & 0x01 != 0;
        if left && !self.left_down {
            self.left_down = true;
            if self.layout.home_at(x, y) {
                self.clear();
                return;
            }
            if self.inside_input(y, screen_h) {
                self.selection = None;
                self.selecting = false;
                self.place_cursor(x);
                return;
            }
            if self.dashboard_visible() {
                if let Some(menu) = self.menu.as_ref() {
                    if let Some(chip) = self.layout.chips.get(menu.chip_index) {
                        let rect =
                            dashboard::menu_rect(self.metrics, self.screen_w, chip, &menu.items);
                        if let Some(index) =
                            dashboard::menu_item_at(&rect, x, y, menu.items.len())
                        {
                            let action = menu.items[index].action;
                            self.close_menu();
                            self.apply_menu(action, vfs);
                            return;
                        }
                    }
                }
                if let Some((index, action)) = self.layout.chip_at(x, y) {
                    match action {
                        ChipAction::Command(command) => {
                            self.close_menu();
                            self.enter(String::from(command), cpu_info, boot_info, vfs);
                        }
                        ChipAction::Drives => self.toggle_menu(index, MenuKind::Drives, vfs),
                        ChipAction::Lang => self.toggle_menu(index, MenuKind::Lang, vfs),
                    }
                    return;
                }
                self.close_menu();
                return;
            }
            if !self.inside_text(y, screen_h) {
                self.selecting = false;
                if let Some(selection) = self.selection.take() {
                    self.mark_row(selection.anchor.0.min(selection.focus.0));
                }
                return;
            }
            let point = self.text_point(x, y, screen_h);
            let previous = self
                .selection
                .map(|current| current.anchor.0.min(current.focus.0));
            self.selection = Some(Selection {
                anchor: point,
                focus: point,
            });
            self.selecting = true;
            let from = previous.map_or(point.0, |row| row.min(point.0));
            self.mark_row(from);
            return;
        }
        if left {
            if !self.selecting {
                return;
            }
            let Some(mut selection) = self.selection else {
                return;
            };
            if self.history.is_empty() {
                return;
            }
            let point = self.text_point(x, y, screen_h);
            if point == selection.focus {
                return;
            }
            let from = selection.focus.0.min(point.0);
            selection.focus = point;
            self.selection = Some(selection);
            self.mark_row(from);
            return;
        }
        if self.left_down {
            self.left_down = false;
            if self.selecting {
                self.selecting = false;
                self.copy_selection();
            }
        }
    }

    fn pointer_editor(&mut self, x: i32, y: i32, buttons: u8) {
        let left = buttons & 0x01 != 0;
        if left && !self.left_down {
            self.left_down = true;
            if y < self.editor_band_top() || y >= self.editor_status_top() {
                return;
            }
            let row = self.editor_row_at(y);
            let before = self.editor.as_ref().map_or(0, |editor| editor.row());
            let text_x = self.editor_text_x();
            let metrics = self.metrics;
            let changed = self.editor.as_mut().map_or(false, |editor| {
                editor.click(row, x - text_x, |ch| metrics.terminal_char_w(ch))
            });
            if !changed {
                return;
            }
            let rows = self.editor_rows();
            let scrolled = self
                .editor
                .as_mut()
                .map_or(false, |editor| editor.ensure_visible(rows));
            if scrolled {
                let region = self.editor_body_rect();
                self.mark_editor(region);
            } else {
                let region = self.editor_row_rect(before);
                self.mark_editor(region);
                let region = self.editor_row_rect(row);
                self.mark_editor(region);
            }
            let region = self.editor_status_rect();
            self.mark_editor(region);
        } else if !left {
            self.left_down = false;
        }
    }

    fn mark_row(&mut self, row: usize) {
        if self.dirty.full {
            return;
        }
        let from = self.dirty.lines_from.unwrap_or(row).min(row);
        self.dirty.lines_from = Some(from);
    }

    fn inside_text(&self, y: i32, screen_h: i32) -> bool {
        if self.history.is_empty() {
            return false;
        }
        let line_height = self.metrics.line_height();
        let (ascent, _) = self.glyph_ascent_descent();
        let top = self.term_start_y(screen_h) - ascent - 1;
        y >= top && y < top + self.history.len() as i32 * line_height
    }

    fn inside_input(&self, y: i32, screen_h: i32) -> bool {
        let (band_y, band_h) = self.input_band(screen_h);
        band_h > 0 && y >= band_y && y < band_y + band_h
    }

    fn place_cursor(&mut self, x: i32) {
        let (input_x, start, end) = self.input_view(self.screen_w);
        self.cursor = line_edit::cursor_at_x(&self.input, start, end, x - input_x, |ch| {
            self.metrics.terminal_char_w(ch)
        });
        self.dirty.input = true;
    }

    fn text_point(&self, x: i32, y: i32, screen_h: i32) -> (usize, usize) {
        if self.history.is_empty() {
            return (0, 0);
        }
        let line_height = self.metrics.line_height();
        let (ascent, _) = self.glyph_ascent_descent();
        let top = self.term_start_y(screen_h) - ascent - 1;
        let row = ((y - top).max(0) / line_height).min(self.history.len() as i32 - 1) as usize;
        let line = &self.history[row].text;
        let target = (x - self.left_x()).max(0);
        let mut width = 0;
        for (index, ch) in line.char_indices() {
            let advance = self.metrics.terminal_char_w(ch);
            if width + advance > target {
                return (row, index);
            }
            width += advance;
        }
        (row, line.len())
    }

    fn selection_span(&self, row: usize, line_len: usize) -> Option<(usize, usize)> {
        let selection = self.selection?;
        let (start, end) = if selection.anchor <= selection.focus {
            (selection.anchor, selection.focus)
        } else {
            (selection.focus, selection.anchor)
        };
        if row < start.0 || row > end.0 {
            return None;
        }
        let from = if row == start.0 { start.1 } else { 0 }.min(line_len);
        let to = if row == end.0 { end.1 } else { line_len }.min(line_len);
        if from >= to {
            None
        } else {
            Some((from, to))
        }
    }

    fn selection_text(&self) -> Option<String> {
        let selection = self.selection?;
        let (start, end) = if selection.anchor <= selection.focus {
            (selection.anchor, selection.focus)
        } else {
            (selection.focus, selection.anchor)
        };
        if start == end {
            return None;
        }
        let mut text = String::new();
        for row in start.0..=end.0 {
            let line = &self.history.get(row)?.text;
            let from = if row == start.0 { start.1 } else { 0 }.min(line.len());
            let to = if row == end.0 { end.1 } else { line.len() }.min(line.len());
            if from < to {
                text.push_str(&line[from..to]);
            }
            if row != end.0 {
                text.push('\n');
            }
        }
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }

    fn copy_selection(&mut self) -> bool {
        match self.selection_text() {
            Some(text) => {
                self.clipboard = text;
                true
            }
            None => false,
        }
    }

    fn copy_or_last(&mut self) {
        if self.copy_selection() {
            return;
        }
        if self.last_output.is_empty() {
            return;
        }
        let mut text = String::new();
        for (index, line) in self.last_output.iter().enumerate() {
            if index > 0 {
                text.push('\n');
            }
            text.push_str(line);
        }
        self.clipboard = text;
    }

    fn history_text(&self) -> String {
        let mut text = String::new();
        for (index, line) in self.history.iter().enumerate() {
            if index > 0 {
                text.push('\n');
            }
            text.push_str(&line.text);
        }
        text
    }

    fn copy_pager(&mut self) {
        let text = self
            .pager
            .as_ref()
            .and_then(|pager| pager.all_text())
            .unwrap_or_else(|| self.history_text());
        if !text.is_empty() {
            self.clipboard = text;
        }
    }

    fn paste(&mut self) {
        if self.clipboard.is_empty() {
            return;
        }
        let multiline = self.clipboard.contains('\n');
        let overflow = self.input.len() + self.clipboard.len() > INPUT_LIMIT;
        if multiline || overflow {
            self.push_line(String::from(tr(Msg::PasteUseEditor)), theme::LAVENDER);
            return;
        }
        let mut changed = false;
        for ch in self.clipboard.chars() {
            if ch.is_control() {
                continue;
            }
            if !line_edit::insert(&mut self.input, &mut self.cursor, ch, INPUT_LIMIT) {
                break;
            }
            changed = true;
        }
        if changed {
            self.dirty.input = true;
        }
    }

    fn draw_history_line(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        row: usize,
        line: &TerminalLine,
        baseline: i32,
    ) {
        if let Some((from, to)) = self.selection_span(row, line.text.len()) {
            let x0 = self.left_x() + self.metrics.terminal_text_width(&line.text[..from]);
            let x1 = self.left_x() + self.metrics.terminal_text_width(&line.text[..to]);
            let (band_y, band_h) = self.glyph_band(baseline);
            if x1 > x0 && band_h > 0 {
                display.fill_rect(
                    x0.max(0) as usize,
                    band_y as usize,
                    (x1 - x0) as usize,
                    band_h as usize,
                    theme::SELECTION,
                );
            }
        }
        let style = self.text_style(line.color);
        let _ = Text::new(&line.text, Point::new(self.left_x(), baseline), style).draw(display);
    }

    fn text_style(&self, color: Rgb888) -> U8g2TextStyle<Rgb888> {
        if self.metrics.large_fonts() {
            U8g2TextStyle::new(u8g2_font_10x20_t_cyrillic, color)
        } else {
            U8g2TextStyle::new(u8g2_font_9x15_t_cyrillic, color)
        }
    }

    fn term_start_y(&self, _screen_h: i32) -> i32 {
        body_top(self.metrics)
    }

    fn left_x(&self) -> i32 {
        self.metrics.scale(40)
    }

    fn input_baseline(&self, screen_h: i32) -> i32 {
        prompt_baseline(self.metrics, screen_h)
    }

    fn input_band(&self, screen_h: i32) -> (i32, i32) {
        self.glyph_band(self.input_baseline(screen_h))
    }

    fn input_view(&self, screen_w: i32) -> (i32, usize, usize) {
        let input_x = self.left_x() + self.metrics.terminal_text_width(PROMPT);
        let caret_w = self.metrics.terminal_char_w('_');
        let available = (screen_w - input_x - self.metrics.scale(40) - caret_w).max(1);
        let (start, end) = line_edit::visible_window(&self.input, self.cursor, available, |ch| {
            self.metrics.terminal_char_w(ch)
        });
        (input_x, start, end)
    }

    fn caret_rect(&self, screen_h: i32, screen_w: i32) -> Option<(i32, i32, i32, i32)> {
        if self.pager.is_some() || self.editor.is_some() {
            return None;
        }
        let (band_y, band_h) = self.input_band(screen_h);
        let (input_x, start, _) = self.input_view(screen_w);
        let x = input_x + self.metrics.terminal_text_width(&self.input[start..self.cursor]);
        Some((x, band_y, self.metrics.terminal_char_w('_'), band_h))
    }

    fn history_band(&self, from: usize, screen_h: i32) -> (i32, i32) {
        let from = from.min(self.history.len());
        if from >= self.history.len() {
            return (0, 0);
        }
        let line_height = self.metrics.line_height();
        let term_start = self.term_start_y(screen_h);
        let (band_y, _) = self.glyph_band(term_start + (from as i32 * line_height));
        let (last_y, last_h) = self
            .glyph_band(term_start + ((self.history.len() - 1) as i32 * line_height));
        (band_y, (last_y + last_h - band_y).max(0))
    }

    pub fn repaint_rect(
        &self,
        dirty: &TerminalDirty,
        screen_h: i32,
        screen_w: i32,
        blink: bool,
    ) -> Option<(i32, i32, i32, i32)> {
        if dirty.full {
            return Some((0, 0, screen_w, screen_h));
        }
        if self.editor.is_some() {
            if let Some(region) = dirty.editor {
                return Some((region.x, region.y, region.w, region.h));
            }
            return None;
        }
        let mut bounds: Option<(i32, i32, i32, i32)> = None;
        let mut add = |x: i32, y: i32, w: i32, h: i32| {
            if w <= 0 || h <= 0 {
                return;
            }
            bounds = Some(match bounds {
                Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x + w), y1.max(y + h)),
                None => (x, y, x + w, y + h),
            });
        };
        if let Some(from) = dirty.lines_from {
            let (y, h) = self.history_band(from, screen_h);
            add(0, y, screen_w, h);
        }
        if dirty.header {
            add(0, 0, screen_w, dashboard::header_height(self.metrics));
        }
        if let Some(region) = dirty.chips {
            add(region.x, region.y, region.w, region.h);
        }
        if let Some(region) = dirty.menu {
            add(region.x, region.y, region.w, region.h);
        }
        if dirty.input {
            let (y, h) = self.input_band(screen_h);
            add(0, y, screen_w, h);
        } else if blink {
            if let Some((x, y, w, h)) = self.caret_rect(screen_h, screen_w) {
                add(x, y, w, h);
            }
        }
        bounds
    }

    fn draw_input_row(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        screen_h: i32,
        cursor_visible: bool,
    ) {
        let prompt_y = self.input_baseline(screen_h);
        let left_x = self.left_x();

        let prompt_style = self.text_style(theme::TEAL);
        let _ = Text::new(PROMPT, Point::new(left_x, prompt_y), prompt_style).draw(display);

        if self.pager.is_some() {
            let hint_x = left_x + self.metrics.terminal_text_width(PROMPT);
            let hint_style = self.text_style(theme::SUBTEXT);
            let _ = Text::new(tr(Msg::PagerHint), Point::new(hint_x, prompt_y), hint_style)
                .draw(display);
            return;
        }

        let screen_w = display.size().width as i32;
        let (input_x, start, end) = self.input_view(screen_w);
        let visible = &self.input[start..end];
        let input_style = self.text_style(theme::WHITE);
        let _ = Text::new(visible, Point::new(input_x, prompt_y), input_style).draw(display);

        if cursor_visible {
            let cursor_x =
                input_x + self.metrics.terminal_text_width(&self.input[start..self.cursor]);
            let cursor_style = self.text_style(theme::TEAL);
            let _ = Text::new("_", Point::new(cursor_x, prompt_y), cursor_style).draw(display);
        }
    }

    fn paint_editor(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        screen_h: i32,
    ) {
        let Some(editor) = self.editor.as_ref() else {
            return;
        };
        let rows = self.editor_rows();
        let line_height = self.metrics.line_height();
        let text_x = self.editor_text_x();
        let available = (self.screen_w - text_x - self.metrics.scale(40)).max(1);
        let digits = count_digits(editor.line_count());
        let scroll = editor.scroll();
        for offset in 0..rows {
            let index = scroll + offset;
            if index >= editor.line_count() {
                break;
            }
            let baseline = body_top(self.metrics) + offset as i32 * line_height;
            self.paint_editor_line(display, editor, index, baseline, text_x, available, digits);
        }
        self.paint_editor_status(display, screen_h);
    }

    fn paint_editor_line(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        editor: &Editor,
        index: usize,
        baseline: i32,
        text_x: i32,
        available: i32,
        digits: usize,
    ) {
        let line = editor.line(index);
        let active = index == editor.row();
        let cursor = if active { editor.col() } else { 0 };
        let (start, end) =
            line_edit::visible_window(line, cursor, available, |ch| self.metrics.terminal_char_w(ch));
        let number = format!("{:>width$}", index + 1, width = digits);
        let number_color = if active { theme::TEAL } else { theme::OVERLAY };
        let style = self.text_style(number_color);
        let _ = Text::new(&number, Point::new(self.left_x(), baseline), style).draw(display);
        let style = self.text_style(theme::TEXT);
        let _ = Text::new(&line[start..end], Point::new(text_x, baseline), style).draw(display);
        if active {
            let x = text_x + self.metrics.terminal_text_width(&line[start..cursor]);
            let (band_y, band_h) = self.glyph_band(baseline);
            if band_h > 0 {
                display.fill_rect_i32(x, band_y, 2, band_h, theme::TEAL);
            }
        }
    }

    fn paint_editor_status(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        screen_h: i32,
    ) {
        let Some(editor) = self.editor.as_ref() else {
            return;
        };
        let baseline = prompt_baseline(self.metrics, screen_h);
        let column = editor.line(editor.row())[..editor.col()].chars().count() + 1;
        let mut text = format!(
            "{}  {}:{}  {}  {}",
            editor.path(),
            editor.row() + 1,
            column,
            crate::kernel::drivers::keymap::layout().label(),
            format_size(editor.bytes() as u64)
        );
        if editor.modified() {
            text.push_str(" *");
        }
        text.push_str("  ");
        let color = match &self.editor_notice {
            Some((notice, color)) => {
                text.push_str(notice);
                *color
            }
            None => {
                text.push_str(tr(Msg::EditorHint));
                theme::SUBTEXT
            }
        };
        let max_px = (self.screen_w - self.left_x() - self.metrics.scale(40)).max(1);
        let style = self.text_style(color);
        let _ = Text::new(
            &self.fit_px(&text, max_px),
            Point::new(self.left_x(), baseline),
            style,
        )
        .draw(display);
    }

    fn fit_px(&self, text: &str, max_px: i32) -> String {
        let (_, end) = line_edit::visible_window(text, 0, max_px, |ch| {
            self.metrics.terminal_char_w(ch)
        });
        if end >= text.len() {
            return String::from(text);
        }
        let cut = line_edit::floor_boundary(text, end.saturating_sub(3));
        let mut out = String::from(&text[..cut]);
        out.push_str("...");
        out
    }

    pub fn redraw_editor(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        screen_h: i32,
        region: Rect,
        bg: Rgb888,
    ) {
        if region.w <= 0 || region.h <= 0 {
            return;
        }
        let Some(editor) = self.editor.as_ref() else {
            return;
        };
        display.fill_rect_i32(region.x, region.y, region.w, region.h, bg);
        let rows = self.editor_rows();
        let line_height = self.metrics.line_height();
        let text_x = self.editor_text_x();
        let available = (self.screen_w - text_x - self.metrics.scale(40)).max(1);
        let digits = count_digits(editor.line_count());
        let scroll = editor.scroll();
        for offset in 0..rows {
            let index = scroll + offset;
            if index >= editor.line_count() {
                break;
            }
            let baseline = body_top(self.metrics) + offset as i32 * line_height;
            let (band_y, _) = self.glyph_band(baseline);
            let row_rect = Rect::new(0, band_y, self.screen_w, line_height);
            if row_rect.intersects(&region) {
                self.paint_editor_line(display, editor, index, baseline, text_x, available, digits);
            }
        }
        if self.editor_status_rect().intersects(&region) {
            self.paint_editor_status(display, screen_h);
        }
        display.flush_rect_i32(region.x, region.y, region.w, region.h);
    }

    fn glyph_ascent_descent(&self) -> (i32, i32) {
        if self.metrics.large_fonts() {
            let r = FontRenderer::new::<u8g2_font_10x20_t_cyrillic>();
            (r.get_ascent() as i32, r.get_descent() as i32)
        } else {
            let r = FontRenderer::new::<u8g2_font_9x15_t_cyrillic>();
            (r.get_ascent() as i32, r.get_descent() as i32)
        }
    }

    fn glyph_band(&self, baseline_y: i32) -> (i32, i32) {
        let (ascent, descent) = self.glyph_ascent_descent();
        let band_y = (baseline_y - ascent - 1).max(0);
        let band_bottom = baseline_y - descent + 1;
        (band_y, (band_bottom - band_y).max(0))
    }

    pub fn redraw_history_from(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        screen_h: i32,
        from: usize,
        bg: Rgb888,
    ) {
        let from = from.min(self.history.len());
        let (band_y, band_h) = self.history_band(from, screen_h);
        if band_h == 0 {
            return;
        }
        let line_height = self.metrics.line_height();
        let term_start = self.term_start_y(screen_h);
        let width = display.size().width as usize;
        display.fill_rect(0, band_y as usize, width, band_h as usize, bg);

        for (i, line) in self.history.iter().enumerate().skip(from) {
            let line_y = term_start + (i as i32 * line_height);
            self.draw_history_line(display, i, line, line_y);
        }

        display.flush_rect(0, band_y as usize, width, band_h as usize);
    }

    pub fn redraw_input_row(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        screen_h: i32,
        cursor_visible: bool,
        bg: Rgb888,
    ) {
        let (band_y, band_h) = self.input_band(screen_h);
        if band_h == 0 {
            return;
        }
        let width = display.size().width as usize;
        display.fill_rect(0, band_y as usize, width, band_h as usize, bg);
        self.draw_input_row(display, screen_h, cursor_visible);
        display.flush_rect(0, band_y as usize, width, band_h as usize);
    }

    pub fn paint_header(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        screen_w: i32,
        bg: Rgb888,
    ) {
        dashboard::paint_header(
            display,
            self.metrics,
            screen_w,
            bg,
            self.hover,
            &self.layout,
        );
    }

    pub fn redraw_header(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        screen_w: i32,
        bg: Rgb888,
    ) {
        self.paint_header(display, screen_w, bg);
        let height = dashboard::header_height(self.metrics).max(0);
        display.flush_rect(0, 0, screen_w.max(0) as usize, height as usize);
    }

    pub fn redraw_chips(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        region: Rect,
        bg: Rgb888,
    ) {
        if !self.dashboard_visible() {
            return;
        }
        dashboard::paint_chips_region(
            display,
            self.metrics,
            &self.layout,
            self.menu.as_ref(),
            self.hover,
            region,
            bg,
        );
    }

    pub fn redraw_menu(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        region: Rect,
    ) {
        let Some(menu) = self.menu.as_ref() else {
            return;
        };
        if !self.dashboard_visible() {
            return;
        }
        dashboard::paint_menu_rows(
            display,
            self.metrics,
            self.screen_w,
            &self.layout,
            menu,
            region,
        );
        display.flush_rect_i32(region.x, region.y, region.w, region.h);
    }

    pub fn redraw_caret(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        screen_h: i32,
        cursor_visible: bool,
        bg: Rgb888,
    ) {
        let screen_w = display.size().width as i32;
        let Some((x, band_y, caret_w, band_h)) = self.caret_rect(screen_h, screen_w) else {
            return;
        };
        if caret_w <= 0 || band_h <= 0 {
            return;
        }
        let origin_x = x.max(0) as usize;
        let origin_y = band_y.max(0) as usize;
        display.fill_rect(origin_x, origin_y, caret_w as usize, band_h as usize, bg);
        let prompt_y = self.input_baseline(screen_h);
        if cursor_visible {
            let style = self.text_style(theme::TEAL);
            let _ = Text::new("_", Point::new(x, prompt_y), style).draw(display);
        } else if let Some(ch) = self.input[self.cursor..].chars().next() {
            let mut buffer = [0u8; 4];
            let style = self.text_style(theme::WHITE);
            let _ = Text::new(ch.encode_utf8(&mut buffer), Point::new(x, prompt_y), style)
                .draw(display);
        }
        display.flush_rect(origin_x, origin_y, caret_w as usize, band_h as usize);
    }

    pub fn render(
        &mut self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        screen_h: i32,
        cursor_visible: bool,
        cpu_info: &CpuInfo,
        boot_info: &BootInfo,
        vfs: &VfsManager,
    ) {
        self.ensure_layout(screen_h);
        let line_height = self.metrics.line_height();

        if self.editor.is_some() {
            self.paint_editor(display, screen_h);
            return;
        }

        if self.history.is_empty() && self.pager.is_none() {
            dashboard::paint(
                display,
                self.metrics,
                self.screen_w,
                screen_h,
                cpu_info,
                boot_info,
                vfs,
                &self.layout,
                self.menu.as_ref(),
                self.hover,
            );
        } else {
            for (i, line) in self.history.iter().enumerate() {
                let line_y = self.term_start_y(screen_h) + (i as i32 * line_height);
                self.draw_history_line(display, i, line, line_y);
            }
        }

        self.draw_input_row(display, screen_h, cursor_visible);
    }
}
