pub mod chip_layout;
pub mod clipboard;
pub mod commands;
pub mod dashboard;
pub mod editor;
pub mod history;
pub mod line_edit;
pub mod listing;
pub mod pager;
pub mod storage_view;
pub mod theme;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use embedded_graphics::geometry::{OriginDimensions, Point};
use embedded_graphics::pixelcolor::Rgb888;
use embedded_graphics::text::Text;
use embedded_graphics::Drawable;
use mindos_common::style::Style;
use u8g2_fonts::fonts::{u8g2_font_10x20_t_cyrillic, u8g2_font_9x15_t_cyrillic};
use u8g2_fonts::{FontRenderer, U8g2TextStyle};
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::drivers::cpu::CpuInfo;
use crate::kernel::drivers::keys::Key;
use crate::kernel::fs::{err_text, FsContext, OpenFile, VfsManager};
use crate::kernel::services::{console, input};
use crate::kernel::ui::Metrics;
use crate::kernel::sysinfo;
use crate::kernel::user;
use crate::kernel::utils::i18n::{current_lang, set_lang, tr, Lang, Msg};
use crate::kernel::utils::bootlog;
use crate::kernel::utils::math::format_size;
use crate::kernel::utils::text::wrap_px;
use crate::kernel::utils::timer::uptime_ms;
use mindos_common::format::{format_uptime_into, UptimeUnits};
use crate::kernel::BootInfo;
use commands::{execute_command, CommandOutput};
use chip_layout::{ChipAction, Hover, Layout, Rect};
use dashboard::{Menu, MenuAction, MenuItem, MenuKind, PROMPT};
use clipboard::{Clipboard, PasteOutcome};
use editor::{Editor, EditorError};
use pager::{PageLine, Pager, PagerState};

const INPUT_LIMIT: usize = 512;
const SESSION_INPUT_LIMIT: usize = 255;
const REPEAT_GAP_MS: u64 = 250;
const REPEAT_DELAY_MS: u64 = 1000;
const REPEAT_RAMP_MS: u64 = 400;
const REPEAT_MAX_STEP: usize = 24;
const SCROLLBACK_ROWS: usize = 512;
const SCROLL_LINES_PER_DETENT: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConsoleMode {
    Recovery,
    User,
}

pub enum SessionEnd {
    Exit(u64),
    Fault,
}

impl SessionEnd {
    pub fn failed(&self) -> bool {
        match self {
            Self::Exit(code) => *code != 0,
            Self::Fault => true,
        }
    }
}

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

fn note_session_drop(reason: &str) {
    use core::sync::atomic::{AtomicU32, Ordering};    static DROPS: AtomicU32 = AtomicU32::new(0);
    let count = DROPS.fetch_add(1, Ordering::Relaxed);
    if count < 8 {
        bootlog::log(&format!(
            "INPUT: session key dropped ({}) at {} ms\n",
            reason,
            uptime_ms()
        ));
    }
}

pub struct TerminalLine {
    pub text: String,
    pub color: Rgb888,
    pub continuation: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Selection {
    anchor: (usize, usize),
    focus: (usize, usize),
}

struct EditSession {
    pid: u32,
    generation: u64,
    context: FsContext,
}

struct PagerSession {
    pid: u32,
    generation: u64,
}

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

fn compact_size(bytes: u64) -> String {
    format_size(bytes).replace(' ', "")
}

pub struct KernelTerminal {
    history: Vec<TerminalLine>,
    input: String,
    cursor: usize,
    input_history: Vec<String>,
    history_pos: Option<usize>,
    draft: String,
    capacity: usize,
    history_scroll: usize,
    pager: Option<Pager>,
    pager_session: Option<PagerSession>,
    pager_history_start: Option<usize>,
    auto_pager: bool,
    dirty: TerminalDirty,
    metrics: Metrics,
    screen_w: i32,
    text_px: i32,
    selection: Option<Selection>,
    clipboard: Clipboard,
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
    edit_session: Option<EditSession>,
    session: Option<user::Session>,
    session_prompt: String,
    session_hint: String,
    session_live: bool,
    progress_visible: bool,
    busy_visible: bool,
    progress_tick: u64,
    session_tail: String,
    session_history: Vec<String>,
    session_pos: Option<usize>,
    session_draft: String,
    session_tail_style: Style,
    session_exec: bool,
    chat_esc_at: Option<u64>,
    force_exit_at: Option<u64>,
    hold_seen: bool,
    mode: ConsoleMode,
    ram_visible: bool,
    ram_events: u64,
    ram_text_cache: Option<String>,
}

impl KernelTerminal {
    pub fn new(
        capacity: usize,
        metrics: Metrics,
        screen_w: i32,
        screen_h: i32,
    ) -> Self {
        let text_px = (screen_w - 2 * metrics.scale(40)).max(8);
        let char_px = metrics
            .terminal_char_w('M')
            .max(metrics.terminal_char_w('Ш'))
            .max(1);
        console::set_columns((text_px / char_px).max(1) as usize);
        let layout = dashboard::layout(metrics, screen_w, screen_h);
        Self {
            history: Vec::new(),
            input: String::new(),
            cursor: 0,
            input_history: Vec::new(),
            history_pos: None,
            draft: String::new(),
            capacity: capacity.max(1),
            history_scroll: 0,
            pager: None,
            pager_session: None,
            pager_history_start: None,
            auto_pager: false,
            dirty: TerminalDirty {
                full: true,
                ..TerminalDirty::default()
            },
            metrics,
            screen_w,
            text_px,
            selection: None,
            clipboard: Clipboard::new(),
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
            edit_session: None,
            session: None,
            session_prompt: String::new(),
            session_hint: String::new(),
            session_live: false,
            progress_visible: false,
            busy_visible: false,
            progress_tick: 0,
            session_tail: String::new(),
            session_history: Vec::new(),
            session_pos: None,
            session_draft: String::new(),
            session_tail_style: Style::Text,
            session_exec: false,
            chat_esc_at: None,
            force_exit_at: None,
            hold_seen: false,
            mode: ConsoleMode::Recovery,
            ram_visible: console::ram_visible(),
            ram_events: 0,
            ram_text_cache: None,
        }
    }

    pub fn set_mode(&mut self, mode: ConsoleMode) {
        if self.mode != mode {
            self.mode = mode;
            self.dirty.full = true;
        }
    }

    pub fn mode(&self) -> ConsoleMode {
        self.mode
    }

    pub fn enter_recovery(&mut self) {
        self.mode = ConsoleMode::Recovery;
        console::set_input_hold(false);
        self.clear();
    }

    pub fn pager_active(&self) -> bool {
        self.pager.is_some()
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
        self.mode == ConsoleMode::Recovery
            && self.editor.is_none()
            && self.history.is_empty()
            && self.pager.is_none()
            && self.session.is_none()
    }

    pub fn invalidate(&mut self) {
        self.dirty.full = true;
    }

    pub fn push_line(&mut self, text: String, color: Rgb888) {
        let rows = wrap_px(&text, self.text_px, &|ch| self.metrics.terminal_char_w(ch));
        for row in rows {
            self.push_row(row, color, false);
        }
    }

    fn push_page_line(&mut self, line: PageLine) {
        self.push_row(line.text, line.color, line.continuation);
    }

    fn push_row(&mut self, text: String, color: Rgb888, continuation: bool) {
        let index = self.history.len();
        while self.history.len() >= self.capacity + SCROLLBACK_ROWS {
            self.history.remove(0);
            if let Some(start) = self.pager_history_start.as_mut() {
                *start = start.saturating_sub(1);
            }
            self.selection = None;
            self.dirty.full = true;
        }
        if self.history_scroll > 0 {
            self.history_scroll = self.history_scroll.saturating_add(1);
        }
        self.history.push(TerminalLine {
            text,
            color,
            continuation,
        });
        self.history_scroll = self.history_scroll.min(self.max_scroll());
        if !self.dirty.full {
            let from = if self.history_scroll == 0 && self.history_rows() > self.capacity {
                self.history_start()
            } else {
                index
            };
            self.dirty.lines_from = Some(self.dirty.lines_from.unwrap_or(from).min(from));
        }
    }

    fn history_rows(&self) -> usize {
        self.history.len()
            + usize::from(self.session_live && !self.session_tail.is_empty())
    }

    fn max_scroll(&self) -> usize {
        self.history_rows().saturating_sub(self.capacity)
    }

    fn history_start(&self) -> usize {
        let rows = self.history_rows();
        let scroll = self.history_scroll.min(rows.saturating_sub(self.capacity));
        rows.saturating_sub(self.capacity + scroll)
    }

    fn scroll_steps(&mut self, lines: usize, up: bool) {
        if self.editor.is_some() || lines == 0 {
            return;
        }
        if up {
            self.history_scroll = self.history_scroll.saturating_add(lines).min(self.max_scroll());
        } else {
            self.history_scroll = self.history_scroll.saturating_sub(lines);
        }
        self.dirty.full = true;
    }

    pub fn scroll_by(&mut self, detents: i32, vfs: &VfsManager) {
        if detents == 0 {
            return;
        }
        let count = detents.unsigned_abs().min(16) as usize;
        if self.pager.is_some() {
            self.scroll_pager(detents > 0, count, vfs);
            return;
        }
        self.scroll_steps(count * SCROLL_LINES_PER_DETENT, detents > 0);
    }

    fn scroll_pager(&mut self, up: bool, detents: usize, vfs: &VfsManager) {
        if self.editor.is_some() {
            return;
        }
        self.auto_pager = false;
        self.clear_selection();
        for _ in 0..detents {
            if self.pager.is_none() {
                break;
            }
            if up {
                self.scroll_steps(SCROLL_LINES_PER_DETENT, true);
            } else if self.history_scroll > 0 {
                self.scroll_steps(SCROLL_LINES_PER_DETENT, false);
            } else {
                self.fill_pager_page(vfs);
            }
        }
    }

    fn scroll_page(&mut self, up: bool) {
        let lines = self.capacity.saturating_sub(1).max(1);
        self.scroll_steps(lines, up);
    }

    pub fn clear(&mut self) {
        self.clear_screen();
        self.session = None;
        self.session_prompt.clear();
        self.session_hint.clear();
        console::clear_session_text();
    }

    fn clear_screen(&mut self) {
        if let Some(session) = self.edit_session.take() {
            user::sched::wake_edit(
                session.pid,
                user::abi::errno(user::abi::EAGAIN),
                session.generation,
            );
        }
        if let Some(session) = self.pager_session.take() {
            self.pager = None;
            self.auto_pager = false;
            user::sched::wake_pager(
                session.pid,
                user::abi::errno(user::abi::EAGAIN),
                session.generation,
            );
        }
        self.history.clear();
        self.history_scroll = 0;
        self.pager_history_start = None;
        self.selection = None;
        self.left_down = false;
        self.selecting = false;
        self.menu = None;
        self.editor = None;
        self.editor_notice = None;
        self.editor_esc_pending = false;
        self.session_tail.clear();
        self.session_tail_style = Style::Text;
        self.session_hint.clear();
        self.session_live = false;
        self.input.clear();
        self.cursor = 0;
        self.history_pos = None;
        self.draft.clear();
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
                    self.push_line(String::from(tr(Msg::NoDrivesDetected)), theme::red());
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

    fn apply_menu(&mut self, action: MenuAction, vfs: &VfsManager) {
        match action {
            MenuAction::Drive(id) => {
                if let Err(err) = vfs.switch_drive(id) {
                    self.push_line(String::from(err_text(err)), theme::red());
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
        vfs: &VfsManager,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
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
                self.enter(entered, cpu_info, boot_info, vfs, display);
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
            Key::PageUp => self.scroll_page(true),
            Key::PageDown => self.scroll_page(false),
            Key::Copy => self.copy_or_last(),
            Key::Paste => {
                if self.paste_input(INPUT_LIMIT) {
                    self.dirty.input = true;
                }
            }
            Key::Escape | Key::Tab | Key::Save | Key::Layout | Key::F11 | Key::Char(_) => {}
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
                self.push_line(String::from(tr(Msg::EditorTooLarge)), theme::red());
            }
            Err(EditorError::Binary) => {
                self.push_line(String::from(tr(Msg::EditorBinary)), theme::red());
            }
        }
    }

    pub fn start_user_edit(&mut self, job: user::edit::Job) {
        match Editor::from_bytes(job.path, &job.content) {
            Ok(mut editor) => {
                let rows = self.editor_rows();
                editor.ensure_visible(rows);
                self.editor = Some(editor);
                self.edit_session = Some(EditSession {
                    pid: job.pid,
                    generation: job.generation,
                    context: job.context,
                });
                self.editor_notice = None;
                self.editor_esc_pending = false;
                self.menu = None;
                let hover = self.hover;
                self.mark_hover(hover, None);
                self.dirty.full = true;
            }
            Err(EditorError::TooLarge) => {
                self.push_line(String::from(tr(Msg::EditorTooLarge)), theme::red());
                user::sched::wake_edit(job.pid, user::abi::errno(user::abi::EFBIG), job.generation);
            }
            Err(EditorError::Binary) => {
                self.push_line(String::from(tr(Msg::EditorBinary)), theme::red());
                user::sched::wake_edit(job.pid, user::abi::errno(user::abi::EINVAL), job.generation);
            }
        }
    }

    pub fn start_user_pager(&mut self, job: user::pager::Job, vfs: &VfsManager) {
        self.pager_session = Some(PagerSession {
            pid: job.pid,
            generation: job.generation,
        });
        self.open_file_pager(job.path, job.handle, vfs);
    }

    fn open_file_pager(&mut self, path: String, handle: OpenFile, vfs: &VfsManager) {
        self.selection = None;
        let mut header = String::from(tr(Msg::CatHeaderPrefix));
        header.push_str(&path);
        self.push_line(header, theme::mauve());
        self.pager_history_start = Some(self.history.len());
        if handle.size() == 0 {
            self.push_line(String::from(tr(Msg::EmptyFile)), theme::overlay());
            self.pager_history_start = None;
            self.finish_pager_session(0);
            return;
        }
        self.pager = Some(Pager::file(handle, self.metrics, self.text_px));
        self.auto_pager = false;
        self.dirty.full = true;
        self.fill_pager_page(vfs);
    }

    fn finish_pager_session(&mut self, code: u64) {
        if let Some(session) = self.pager_session.take() {
            user::sched::wake_pager(session.pid, code, session.generation);
        }
    }

    pub fn text_editor_active(&self) -> bool {
        self.editor.is_some()
    }

    pub fn blink_editor(&mut self) {
        if let Some(editor) = self.editor.as_ref() {
            let row = editor.row();
            let region = self.editor_row_rect(row);
            self.mark_editor(region);
        }
    }

    fn finish_edit_session(&mut self, code: u64) {
        if let Some(session) = self.edit_session.take() {
            user::sched::wake_edit(session.pid, code, session.generation);
        }
    }

    fn handle_editor_key(&mut self, key: Key, vfs: &VfsManager) {
        if key == Key::Save {
            self.save_editor(vfs);
            return;
        }
        let repeat = if key == Key::Backspace {
            self.backspace_step(uptime_ms())
        } else {
            1
        };
        let modified = self.editor.as_ref().map_or(false, |editor| editor.modified());
        if key == Key::Escape {
            if modified && !self.editor_esc_pending {
                self.editor_esc_pending = true;
                self.editor_notice = Some((String::from(tr(Msg::EditorUnsaved)), theme::lavender()));
                let region = self.editor_status_rect();
                self.mark_editor(region);
                return;
            }
            self.editor = None;
            self.editor_notice = None;
            self.editor_esc_pending = false;
            self.dirty.full = true;
            self.finish_edit_session(0);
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
                    for _ in 0..repeat {
                        editor.backspace();
                    }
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
                        editor.insert_text(clipboard.text());
                    }
                }
                Key::Copy => {
                    let row = editor.row();
                    let mut copied = String::from(editor.line(row));
                    if row + 1 < editor.line_count() {
                        copied.push('\n');
                    }
                    self.clipboard.set(copied);
                    notice = Some(tr(Msg::EditorCopied));
                }
                Key::Escape | Key::Save | Key::Layout | Key::F11 | Key::PageUp | Key::PageDown => {}
            }
            let structural = editor.line_count() != before_lines;
            let scrolled = editor.ensure_visible(rows);
            (before_row, editor.row(), structural, scrolled, notice)
        };
        let (before_row, after_row, structural, scrolled, notice) = outcome;
        if let Some(text) = notice {
            self.editor_notice = Some((String::from(text), theme::teal()));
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

    fn save_editor(&mut self, vfs: &VfsManager) {
        let Some(editor) = self.editor.as_ref() else {
            return;
        };
        let path = String::from(editor.path());
        let data = editor.to_bytes();
        let saved = match self.edit_session.as_ref() {
            Some(session) => vfs.write_file_in(&session.context, &path, &data),
            None => vfs.write_file(&path, &data),
        };
        match saved {
            Ok(()) => {
                if let Some(editor) = self.editor.as_mut() {
                    editor.mark_saved();
                }
                let mut msg = String::from(tr(Msg::EditorSavedPrefix));
                msg.push_str(&path);
                self.editor_notice = Some((msg, theme::green()));
            }
            Err(err) => {
                self.editor_notice = Some((String::from(err_text(err)), theme::red()));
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
            .map_or(2, |editor| count_digits(editor.line_count()).max(2));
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

    fn backspace_step(&mut self, now: u64) -> usize {
        let gap = now.saturating_sub(self.backspace_last_ms);
        self.backspace_hold_ms = if gap > REPEAT_GAP_MS {
            0
        } else {
            self.backspace_hold_ms.saturating_add(gap)
        };
        self.backspace_last_ms = now;
        if self.backspace_hold_ms < REPEAT_DELAY_MS {
            1
        } else {
            (1 + ((self.backspace_hold_ms - REPEAT_DELAY_MS) / REPEAT_RAMP_MS) as usize)
                .min(REPEAT_MAX_STEP)
        }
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
        let step = self.backspace_step(now);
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
        history::remember(&mut self.input_history, entered);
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
        vfs: &VfsManager,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
    ) {
        self.cursor = 0;
        self.history_scroll = 0;
        if self.history.is_empty() {
            self.dirty.full = true;
        }
        self.push_line(String::new(), theme::text());
        let mut cmd_line = String::from(PROMPT);
        cmd_line.push_str(&entered);
        self.push_line(cmd_line, theme::teal());
        self.push_line(String::new(), theme::text());

        self.last_output.clear();
        let mut started = 0u64;
        let mut progress = |done: u64, total: u64| {
            if started == 0 {
                started = uptime_ms();
            }
            self.paint_scan_progress(display, done, total, started);
        };
        match execute_command(&entered, cpu_info, boot_info, vfs, &mut progress) {
            CommandOutput::Single(text, color) => {
                self.last_output.push(text.clone());
                self.push_line(text, color)
            }
            CommandOutput::Multiple(lines) => {
                self.last_output
                    .extend(lines.iter().map(|(text, _)| text.clone()));
                self.emit_output(lines, vfs)
            }
            CommandOutput::Clear => {
                self.last_output.clear();
                self.clear()
            }
            CommandOutput::StartFilePager { path, handle } => {
                self.last_output.clear();
                self.open_file_pager(path, handle, vfs);
            }
            CommandOutput::StartLogPager { lines } => {
                self.last_output = lines.clone();
                self.start_log_pager(lines, false, vfs);
            }
            CommandOutput::StartEditor { path, content } => {
                self.last_output.clear();
                self.open_editor(path, content);
            }
            CommandOutput::StartUser => {
                self.last_output.clear();
                self.input.clear();
                self.cursor = 0;
                self.session_tail.clear();
                self.session_tail_style = Style::Text;
                if let Err(err) = self.start_user_session(user::embedded_init(), "") {
                    self.push_line(
                        format!("{} {}", tr(Msg::UserFailed), err),
                        theme::red(),
                    );
                }
            }
        }
        self.dirty.input = true;
    }

    pub fn session_active(&self) -> bool {
        self.session.is_some()
    }

    pub fn chat_session(&self) -> bool {
        self.session.is_some() && !self.session_hint.is_empty()
    }

    pub fn session_busy(&self) -> bool {
        self.session.is_some() && console::session_busy()
    }

    pub fn progress_active(&self) -> bool {
        console::progress_active()
    }

    pub fn request_chat_cancel(&mut self) {
        let now = uptime_ms();
        let busy = console::session_busy();
        let second = self
            .chat_esc_at
            .is_some_and(|at| now.saturating_sub(at) < 2_000);
        let exit = !busy || second;
        console::request_session_cancel(exit);
        self.chat_esc_at = Some(now);
        if exit {
            self.force_exit_at = Some(now.saturating_add(4_000));
        }
        bootlog::log(&format!(
            "USER: chat escape busy {} code {}\n",
            busy as u8,
            if exit { 2 } else { 1 }
        ));
        input::reset();
        self.dirty.input = true;
    }

    pub fn request_copy_cancel(&mut self) {
        console::request_session_cancel(false);
        input::reset();
        self.dirty.input = true;
    }

    pub fn cancel_input(&mut self) {
        if self.input.is_empty() {
            return;
        }
        self.input.clear();
        self.cursor = 0;
        self.session_pos = None;
        self.session_draft.clear();
        input::replace_line(&self.input);
        self.dirty.input = true;
    }

    pub fn watchdog_expired(&mut self) -> bool {
        if !console::session_busy() {
            self.chat_esc_at = None;
            self.force_exit_at = None;
            return false;
        }
        self.session.is_some()
            && self.force_exit_at.is_some_and(|at| uptime_ms() >= at)
    }

    pub fn session_executed(&self) -> bool {
        self.session_exec
    }

    pub fn start_user_session(
        &mut self,
        bytes: &[u8],
        prompt: &str,
    ) -> Result<(), &'static str> {
        self.session = None;
        console::clear_progress();
        console::clear_session_text();
        console::set_input_hold(true);
        match user::start_session(bytes) {
            Ok(session) => {
                self.input.clear();
                self.cursor = 0;
                self.session_prompt = String::from(prompt);
                self.session_hint.clear();
                self.session_live = false;
                self.session_tail.clear();
                self.session_tail_style = Style::Text;
                self.session_exec = false;
                self.history_scroll = 0;
                self.chat_esc_at = None;
                self.force_exit_at = None;
                self.hold_seen = false;
                self.busy_visible = false;
                self.session = Some(session);
                self.dirty.full = true;
                Ok(())
            }
            Err(error) => Err(error.as_str()),
        }
    }

    pub fn handle_session_key(&mut self, key: Key) {
        if console::session_busy() {
            note_session_drop("busy");
            return;
        }
        if !self.chat_session() && console::input_hold() {
            note_session_drop("hold");
            match key {
                Key::PageUp => self.scroll_page(true),
                Key::PageDown => self.scroll_page(false),
                _ => {}
            }
            return;
        }
        match key {
            Key::PageUp => self.scroll_page(true),
            Key::PageDown => self.scroll_page(false),
            Key::Char(c) if !c.is_control() => {
                if line_edit::insert(&mut self.input, &mut self.cursor, c, SESSION_INPUT_LIMIT) {
                    input::replace_line(&self.input);
                    self.session_pos = None;
                    self.session_draft.clear();
                    self.dirty.input = true;
                }
            }
            Key::Backspace => {
                if line_edit::backspace(&mut self.input, &mut self.cursor) {
                    input::replace_line(&self.input);
                    self.session_pos = None;
                    self.session_draft.clear();
                    self.dirty.input = true;
                }
            }
            Key::Delete => {
                if line_edit::delete(&mut self.input, &mut self.cursor) {
                    input::replace_line(&self.input);
                    self.session_pos = None;
                    self.session_draft.clear();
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
            Key::Up => self.session_previous(),
            Key::Down => self.session_next(),
            Key::Copy => self.copy_or_last(),
            Key::Paste => {
                if self.paste_input(SESSION_INPUT_LIMIT) {
                    input::replace_line(&self.input);
                    self.session_pos = None;
                    self.session_draft.clear();
                    self.dirty.input = true;
                }
            }
            Key::Enter => {
                for pending in console::drain_lines() {
                    let color = theme::style_color(pending.style);
                    self.push_line(pending.text, color);
                }
                let tail = console::take_tail();
                if !self.input.is_empty() {
                    if self.session_hint.is_empty() {
                        let mut line = self.session_prompt.clone();
                        line.push_str(&tail.text);
                        line.push_str(&self.input);
                        self.push_line(line, theme::teal());
                        self.push_line(String::new(), theme::text());
                    }
                    self.record_session_history();
                }
                input::replace_line(&self.input);
                input::push_key(key);
                self.session_pos = None;
                self.session_draft.clear();
                self.session_tail.clear();
                self.session_tail_style = Style::Text;
                self.history_scroll = 0;
                self.input.clear();
                self.cursor = 0;
                self.dirty.input = true;
            }
            _ => {}
        }
    }

    fn record_session_history(&mut self) {
        let text = self.input.clone();
        history::remember(&mut self.session_history, &text);
    }

    fn set_session_input(&mut self, text: String) {
        self.input = text;
        self.cursor = self.input.len();
        input::replace_line(&self.input);
        self.dirty.input = true;
    }

    fn session_previous(&mut self) {
        if self.session_history.is_empty() {
            return;
        }
        let next = match self.session_pos {
            None => {
                self.session_draft = self.input.clone();
                self.session_history.len() - 1
            }
            Some(0) => 0,
            Some(position) => position - 1,
        };
        self.session_pos = Some(next);
        let text = self.session_history[next].clone();
        self.set_session_input(text);
    }

    fn session_next(&mut self) {
        let Some(position) = self.session_pos else {
            return;
        };
        if position + 1 < self.session_history.len() {
            self.session_pos = Some(position + 1);
            let text = self.session_history[position + 1].clone();
            self.set_session_input(text);
        } else {
            self.session_pos = None;
            let draft = core::mem::take(&mut self.session_draft);
            self.set_session_input(draft);
        }
    }

    pub fn close_session(&mut self) -> bool {
        if self.session.take().is_some() {
            if let Some(session) = self.pager_session.take() {
                self.pager = None;
                self.pager_history_start = None;
                self.auto_pager = false;
                user::sched::wake_pager(
                    session.pid,
                    user::abi::errno(user::abi::EAGAIN),
                    session.generation,
                );
            }
            console::clear_progress();
            console::clear_session_text();
            console::set_input_hold(false);
            self.session_prompt.clear();
            self.session_hint.clear();
            self.session_live = false;
            self.history_scroll = 0;
            self.input.clear();
            self.cursor = 0;
            self.session_tail.clear();
            self.session_exec = false;
            self.chat_esc_at = None;
            self.force_exit_at = None;
            self.hold_seen = false;
            self.busy_visible = false;
            self.push_line(String::from(tr(Msg::SessionStopped)), theme::overlay());
            self.dirty.full = true;
            true
        } else {
            false
        }
    }

    pub fn tick_session(&mut self) -> Option<SessionEnd> {
        let (lines, finished, exec, exit, fault) = {
            let Some(session) = self.session.as_mut() else {
                return None;
            };
            let step = session.step();
            (step.lines, step.finished, step.exec, step.exit, step.fault)
        };
        let lines = lines;
        let hold = console::input_hold();
        if self.hold_seen && !hold {
            self.history_scroll = 0;
            self.dirty.full = true;
        }
        self.hold_seen = hold;
        if exec {
            self.session_exec = true;
            self.session_tail.clear();
            self.session_tail_style = Style::Text;
        }
        let next_prompt = console::session_prompt().unwrap_or_default();
        if next_prompt != self.session_prompt {
            self.session_prompt = next_prompt;
            self.dirty.input = true;
        }
        let next_hint = console::session_hint().unwrap_or_default();
        if next_hint != self.session_hint {
            self.session_hint = next_hint;
            self.dirty.input = true;
        }
        if console::take_clear() {
            self.clear_screen();
        }
        for line in lines {
            let color = theme::style_color(line.style);
            self.push_line(line.text, color);
        }
        for line in console::drain_lines() {
            let color = theme::style_color(line.style);
            self.push_line(line.text, color);
        }
        let tail = console::tail_line();
        if console::input_hold() {
            if !self.input.is_empty() {
                self.input.clear();
                self.cursor = 0;
                self.dirty.input = true;
            }
            if !tail.text.trim().is_empty() {
                console::set_input_hold(false);
            }
        }
        let custom = self.custom_session();
        if !custom && self.session_live {
            self.session_live = false;
            self.dirty.full = true;
        }
        if self.editor.is_none() {
            if tail.text.is_empty() {
                if !self.session_tail.is_empty() {
                    self.session_tail.clear();
                    self.session_tail_style = Style::Text;
                }
                if self.session_live {
                    self.session_live = false;
                    self.dirty.full = true;
                }
            } else {
                if custom && !self.session_live {
                    if self.history.len() >= self.capacity {
                        self.history.remove(0);
                        self.selection = None;
                        self.dirty.lines_from = Some(0);
                    }
                    self.session_live = true;
                }
                if self.session_tail != tail.text || self.session_tail_style != tail.style {
                    self.session_tail = tail.text;
                    self.session_tail_style = tail.style;
                    let from = self.history.len();
                    self.dirty.lines_from =
                        Some(self.dirty.lines_from.unwrap_or(from).min(from));
                }
            }
        }
        let busy_now = console::session_busy();
        if busy_now != self.busy_visible {
            self.busy_visible = busy_now;
            self.dirty.input = true;
        }
        let progress_now = uptime_ms();
        let progress_active = console::progress_active();
        if progress_active != self.progress_visible
            || (progress_active && progress_now.saturating_sub(self.progress_tick) >= 100)
        {
            self.progress_visible = progress_active;
            self.progress_tick = progress_now;
            self.dirty.input = true;
        }
        if !finished {
            return None;
        }

        self.session = None;
        self.edit_session = None;
        self.busy_visible = false;
        if let Some(session) = self.pager_session.take() {
            self.pager = None;
            self.pager_history_start = None;
            self.auto_pager = false;
            user::sched::wake_pager(
                session.pid,
                user::abi::errno(user::abi::EAGAIN),
                session.generation,
            );
        }
        console::clear_progress();
        console::clear_session_text();
        self.session_prompt.clear();
        self.session_hint.clear();
        self.session_live = false;
        self.history_scroll = 0;
        self.input.clear();
        self.cursor = 0;
        self.dirty.input = true;
        self.chat_esc_at = None;
        self.force_exit_at = None;
        self.hold_seen = false;
        if !self.session_tail.is_empty() {
            let tail = core::mem::take(&mut self.session_tail);
            if self.session_tail_style != Style::Command {
                let color = theme::style_color(self.session_tail_style);
                self.push_line(tail, color);
            }
            self.session_tail_style = Style::Text;
        }
        if let Some(fault) = fault {
            bootlog::log(&format!(
                "USER: fault kind={} error={:#x} rip={:#x} addr={:#x}\n",
                user::fault::name(fault.kind),
                fault.error,
                fault.rip,
                fault.address
            ));
            self.push_line(
                format!(
                    "{}: {} @ {:#x} addr {:#x} err {:#x}",
                    tr(Msg::UserFault),
                    user::fault::name(fault.kind),
                    fault.rip,
                    fault.address,
                    fault.error
                ),
                theme::red(),
            );
            return Some(SessionEnd::Fault);
        }
        let code = exit.unwrap_or(0);
        if code != 0 {
            self.push_line(
                format!("{}: {:#x}", tr(Msg::UserExitPrefix), code),
                theme::overlay(),
            );
        }
        Some(SessionEnd::Exit(code))
    }

    pub fn auto_pager_active(&self) -> bool {
        self.pager.is_some() && self.auto_pager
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
        self.pager_history_start = Some(self.history.len());
        self.pager = Some(Pager::output(rows, self.metrics, self.text_px));
        self.auto_pager = false;
        self.dirty.full = true;
        self.fill_pager_page(vfs);
    }

    pub fn advance_pager(&mut self, vfs: &VfsManager) {
        self.fill_pager_page(vfs);
    }

    pub fn start_log_pager(&mut self, lines: Vec<String>, auto: bool, vfs: &VfsManager) {
        self.push_line(String::from(tr(Msg::LogTitle)), theme::mauve());
        self.selection = None;
        self.pager_history_start = Some(self.history.len());
        self.pager = Some(Pager::text(lines, self.metrics, self.text_px));
        self.auto_pager = auto;
        self.dirty.full = true;
        self.fill_pager_page(vfs);
    }

    fn handle_pager_key(&mut self, key: Key, vfs: &VfsManager) {
        self.auto_pager = false;
        match key {
            Key::Char('q') | Key::Char('Q') | Key::Escape => {
                self.clear_selection();
                self.pager = None;
                self.pager_history_start = None;
                self.auto_pager = false;
                self.dirty.full = true;
                self.push_line(String::new(), theme::text());
                self.push_line(String::from(tr(Msg::PagerQuit)), theme::overlay());
                self.finish_pager_session(0);
            }
            Key::Copy => self.copy_pager(),
            Key::Save | Key::Layout | Key::Paste | Key::F11 => {}
            _ => {
                self.clear_selection();
                self.fill_pager_page(vfs);
            }
        }
    }

    fn fill_pager_page(&mut self, vfs: &VfsManager) {
        if self.pager.is_none() {
            return;
        }

        let clear_first = self
            .pager
            .as_ref()
            .map(|pager| pager.is_output())
            .unwrap_or(false);
        if clear_first {
            self.clear();
        }

        let page_len = self.capacity.saturating_sub(2);
        let mut page: Vec<PageLine> = Vec::new();
        let state = match self.pager.as_mut() {
            Some(pager) => pager.next_page(vfs, &mut page, page_len),
            None => return,
        };

        for line in page {
            self.push_page_line(line);
        }

        match state {
            PagerState::Running => {}
            PagerState::Eof => {
                let end = match self.pager.as_ref() {
                    Some(pager) if pager.is_log() => tr(Msg::LogEnd),
                    Some(pager) if pager.is_output() => tr(Msg::OutputEnd),
                    _ => tr(Msg::PagerEnd),
                };
                self.pager = None;
                self.pager_history_start = None;
                self.auto_pager = false;
                self.dirty.full = true;
                self.push_line(String::new(), theme::text());
                self.push_line(String::from(end), theme::overlay());
                self.finish_pager_session(0);
            }
            PagerState::Binary => {
                let size = self.pager.as_ref().map(|pager| pager.size()).unwrap_or(0);
                self.pager = None;
                self.pager_history_start = None;
                self.auto_pager = false;
                self.dirty.full = true;
                let msg = format!(
                    "{}{}{}",
                    tr(Msg::BinaryPrefix),
                    size,
                    tr(Msg::BytesSuffix)
                );
                self.push_line(String::new(), theme::text());
                self.push_line(msg, theme::lavender());
                self.finish_pager_session(0);
            }
            PagerState::Error(err) => {
                self.pager = None;
                self.pager_history_start = None;
                self.auto_pager = false;
                self.dirty.full = true;
                self.push_line(String::new(), theme::text());
                self.push_line(String::from(err_text(err)), theme::red());
                self.finish_pager_session(0);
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
        vfs: &VfsManager,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
    ) {
        if self.pager.is_some() {
            if self.hover.take().is_some() {
                self.dirty.header = true;
                self.dirty.chips = self.layout.band();
            }
            let left = buttons & 0x01 != 0;
            if left && !self.left_down {
                self.left_down = true;
                self.begin_selection(x, y, screen_h);
                return;
            }
            self.update_selection(x, y, left, screen_h);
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
            if self.mode == ConsoleMode::Recovery && self.layout.home_at(x, y) {
                self.clear();
                return;
            }
            if self.inside_input(y, screen_h) {
                self.selecting = false;
                self.clear_selection();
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
                            self.enter(String::from(command), cpu_info, boot_info, vfs, display);
                        }
                        ChipAction::Drives => self.toggle_menu(index, MenuKind::Drives, vfs),
                        ChipAction::Lang => self.toggle_menu(index, MenuKind::Lang, vfs),
                    }
                    return;
                }
                self.close_menu();
                return;
            }
            self.begin_selection(x, y, screen_h);
            return;
        }
        self.update_selection(x, y, left, screen_h);
    }

    fn begin_selection(&mut self, x: i32, y: i32, screen_h: i32) {
        if !self.inside_text(y, screen_h) {
            self.selecting = false;
            self.clear_selection();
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
    }

    fn update_selection(&mut self, x: i32, y: i32, left: bool, screen_h: i32) {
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
        let rows = self.history_rows();
        let start = self.history_start();
        let end = (start + self.capacity).min(rows);
        if start >= end {
            return false;
        }
        let line_height = self.metrics.line_height();
        let (ascent, _) = self.glyph_ascent_descent();
        let top = self.term_start_y(screen_h) - ascent - 1;
        y >= top && y < top + (end - start) as i32 * line_height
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
        let rows = self.history_rows();
        let start = self.history_start();
        let end = (start + self.capacity).min(rows);
        if start >= end {
            return (0, 0);
        }
        let line_height = self.metrics.line_height();
        let (ascent, _) = self.glyph_ascent_descent();
        let top = self.term_start_y(screen_h) - ascent - 1;
        let offset = ((y - top).max(0) / line_height) as usize;
        let row = (start + offset.min(end - start - 1)).min(self.history.len() - 1);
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
        clipboard::selection_text(
            |row| {
                self.history
                    .get(row)
                    .map(|line| (line.text.as_str(), line.continuation))
            },
            start,
            end,
        )
    }

    fn clear_selection(&mut self) {
        if let Some(selection) = self.selection.take() {
            self.mark_row(selection.anchor.0.min(selection.focus.0));
        }
    }

    fn copy_selection(&mut self) -> bool {
        match self.selection_text() {
            Some(text) => {
                self.clipboard.set(text);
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
        self.clipboard.set(text);
    }

    fn copy_pager(&mut self) {
        if self.copy_selection() {
            return;
        }
        let text = match self.pager.as_ref().and_then(|pager| pager.all_text()) {
            Some(text) => text,
            None => match self.pager_history_start {
                Some(start) => clipboard::range_text(
                    |row| {
                        self.history
                            .get(row)
                            .map(|line| (line.text.as_str(), line.continuation))
                    },
                    start,
                    self.history.len(),
                ),
                None => String::new(),
            },
        };
        if !text.is_empty() {
            self.clipboard.set(text);
        }
    }

    fn paste_input(&mut self, limit: usize) -> bool {
        match clipboard::paste_line(
            self.clipboard.text(),
            &mut self.input,
            &mut self.cursor,
            limit,
        ) {
            PasteOutcome::Inserted => true,
            PasteOutcome::Empty => false,
            PasteOutcome::Rejected => {
                self.push_line(String::from(tr(Msg::PasteUseEditor)), theme::lavender());
                false
            }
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
                    theme::selection(),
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

    fn prompt_text(&self) -> &str {
        if self.session.is_some() {
            self.session_prompt.as_str()
        } else {
            PROMPT
        }
    }

    fn custom_session(&self) -> bool {
        self.session.is_some() && !self.session_prompt.is_empty()
    }

    fn input_view(&self, screen_w: i32) -> (i32, usize, usize) {
        let tail_width = if self.custom_session() {
            0
        } else {
            self.metrics.terminal_text_width(&self.session_tail)
        };
        let input_x = self.left_x()
            + self.metrics.terminal_text_width(self.prompt_text())
            + tail_width;
        let caret_w = self.metrics.terminal_char_w('_');
        let available = (screen_w - input_x - self.metrics.scale(40) - caret_w).max(1);
        let (start, end) = line_edit::visible_window(&self.input, self.cursor, available, |ch| {
            self.metrics.terminal_char_w(ch)
        });
        (input_x, start, end)
    }

    fn caret_rect(&self, screen_h: i32, screen_w: i32) -> Option<(i32, i32, i32, i32)> {
        if self.pager.is_some() || self.editor.is_some() || self.idle_hint().is_some() {
            return None;
        }
        if self.session.is_some()
            && !self.prompt_text().is_empty()
            && !self.session_tail.is_empty()
        {
            return None;
        }
        let (band_y, band_h) = self.input_band(screen_h);
        let (input_x, start, _) = self.input_view(screen_w);
        let x = input_x + self.metrics.terminal_text_width(&self.input[start..self.cursor]);
        Some((x, band_y, self.metrics.terminal_char_w('_'), band_h))
    }

    fn idle_hint(&self) -> Option<&str> {
        if self.pager.is_some() || self.editor.is_some() || !self.input.is_empty() {
            return None;
        }
        if self.session.is_some() {
            return (!self.session_hint.is_empty()).then_some(self.session_hint.as_str());
        }
        (self.mode == ConsoleMode::Recovery).then_some(tr(Msg::RecoveryHint))
    }

    fn history_band(&self, from: usize, screen_h: i32) -> (i32, i32) {
        let rows = self.history_rows();
        let start = self.history_start();
        let end = (start + self.capacity).min(rows);
        let from = from.max(start).min(end);
        if from >= end {
            return (0, 0);
        }
        let line_height = self.metrics.line_height();
        let term_start = self.term_start_y(screen_h);
        let (band_y, _) = self.glyph_band(term_start + ((from - start) as i32 * line_height));
        let (last_y, last_h) =
            self.glyph_band(term_start + ((end - 1 - start) as i32 * line_height));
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
        if self.session.is_some() {
            if let Some((done, total, kind, started)) = console::progress() {
                self.draw_progress(display, done, total, kind, started);
                return;
            }
        }
        let prompt_y = self.input_baseline(screen_h);
        let left_x = self.left_x();
        let prompt = self.prompt_text();
        let custom = self.custom_session();

        if self.chat_session() && console::session_busy() {
            let hint_style = self.text_style(theme::subtext());
            let _ = Text::new(tr(Msg::ChatStopHint), Point::new(left_x, prompt_y), hint_style)
                .draw(display);
            return;
        }

        let prompt_style = self.text_style(theme::teal());
        let _ = Text::new(prompt, Point::new(left_x, prompt_y), prompt_style).draw(display);

        let screen_w = display.size().width as i32;
        let (input_x, start, end) = self.input_view(screen_w);
        let tail_x = left_x + self.metrics.terminal_text_width(prompt);
        if self.session.is_some() && !custom && !self.session_tail.is_empty() {
            let tail_style = self.text_style(theme::style_color(self.session_tail_style));
            let _ = Text::new(&self.session_tail, Point::new(tail_x, prompt_y), tail_style)
                .draw(display);
        }

        if self.pager.is_some() {
            let hint_x = input_x;
            let hint_style = self.text_style(theme::subtext());
            let _ = Text::new(tr(Msg::PagerHint), Point::new(hint_x, prompt_y), hint_style)
                .draw(display);
            return;
        }

        if let Some(hint) = self.idle_hint() {
            let hint_x = left_x + self.metrics.terminal_text_width(prompt);
            let hint_style = self.text_style(theme::subtext());
            let _ = Text::new(hint, Point::new(hint_x, prompt_y), hint_style).draw(display);
            return;
        }

        let visible = &self.input[start..end];
        let input_style = self.text_style(theme::white());
        let _ = Text::new(visible, Point::new(input_x, prompt_y), input_style).draw(display);

        if cursor_visible {
            let cursor_x =
                input_x + self.metrics.terminal_text_width(&self.input[start..self.cursor]);
            let cursor_style = self.text_style(theme::teal());
            let _ = Text::new("_", Point::new(cursor_x, prompt_y), cursor_style).draw(display);
        }
    }

    fn paint_editor(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        screen_h: i32,
        cursor_visible: bool,
    ) {
        let Some(editor) = self.editor.as_ref() else {
            return;
        };
        let rows = self.editor_rows();
        let line_height = self.metrics.line_height();
        let text_x = self.editor_text_x();
        let available = (self.screen_w - text_x - self.metrics.scale(40)).max(1);
        let digits = count_digits(editor.line_count()).max(2);
        let scroll = editor.scroll();
        for offset in 0..rows {
            let index = scroll + offset;
            if index >= editor.line_count() {
                break;
            }
            let baseline = body_top(self.metrics) + offset as i32 * line_height;
            self.paint_editor_line(
                display,
                editor,
                index,
                baseline,
                text_x,
                available,
                digits,
                cursor_visible,
            );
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
        cursor_visible: bool,
    ) {
        let line = editor.line(index);
        let active = index == editor.row();
        let cursor = if active { editor.col() } else { 0 };
        let (start, end) =
            line_edit::visible_window(line, cursor, available, |ch| self.metrics.terminal_char_w(ch));
        let number = format!("{:0width$}", index + 1, width = digits);
        let number_color = if active { theme::teal() } else { theme::overlay() };
        let style = self.text_style(number_color);
        let _ = Text::new(&number, Point::new(self.left_x(), baseline), style).draw(display);
        let style = self.text_style(theme::text());
        let _ = Text::new(&line[start..end], Point::new(text_x, baseline), style).draw(display);
        if active && cursor_visible {
            let x = text_x + self.metrics.terminal_text_width(&line[start..cursor]);
            let (band_y, band_h) = self.glyph_band(baseline);
            if band_h > 0 {
                display.fill_rect_i32(x, band_y, 2, band_h, theme::teal());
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
                theme::subtext()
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
        cursor_visible: bool,
    ) {
        if region.w <= 0 || region.h <= 0 {
            return;
        }
        let Some(editor) = self.editor.as_ref() else {
            return;
        };
        display.fill_background_rect_i32(region.x, region.y, region.w, region.h);
        let rows = self.editor_rows();
        let line_height = self.metrics.line_height();
        let text_x = self.editor_text_x();
        let available = (self.screen_w - text_x - self.metrics.scale(40)).max(1);
        let digits = count_digits(editor.line_count()).max(2);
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
                self.paint_editor_line(
                    display,
                    editor,
                    index,
                    baseline,
                    text_x,
                    available,
                    digits,
                    cursor_visible,
                );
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
    ) {
        let rows = self.history_rows();
        let start = self.history_start();
        let end = (start + self.capacity).min(rows);
        let from = from.max(start).min(end);
        let (band_y, band_h) = self.history_band(from, screen_h);
        if band_h == 0 {
            return;
        }
        let line_height = self.metrics.line_height();
        let term_start = self.term_start_y(screen_h);
        let width = display.size().width as usize;
        display.fill_background_rect(0, band_y as usize, width, band_h as usize);

        for i in from..self.history.len().min(end) {
            let line_y = term_start + ((i - start) as i32 * line_height);
            self.draw_history_line(display, i, &self.history[i], line_y);
        }
        if self.session_live && !self.session_tail.is_empty() && self.history_scroll == 0 {
            let index = self.history.len();
            if index >= start && index < end {
                let line_y = term_start + ((index - start) as i32 * line_height);
                let line = TerminalLine {
                    text: self.session_tail.clone(),
                    color: theme::style_color(self.session_tail_style),
                    continuation: false,
                };
                self.draw_history_line(display, index, &line, line_y);
            }
        }

        display.flush_rect(0, band_y as usize, width, band_h as usize);
    }

    pub fn redraw_input_row(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        screen_h: i32,
        cursor_visible: bool,
    ) {
        let (band_y, band_h) = self.input_band(screen_h);
        if band_h == 0 {
            return;
        }
        let width = display.size().width as usize;
        display.fill_background_rect(0, band_y as usize, width, band_h as usize);
        self.draw_input_row(display, screen_h, cursor_visible);
        display.flush_rect(0, band_y as usize, width, band_h as usize);
    }

    fn draw_progress(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        done: u64,
        total: u64,
        kind: u64,
        started: u64,
    ) {
        let label = if kind == mindos_common::progress::THINK {
            Msg::ChatThinking
        } else if kind == mindos_common::progress::LOAD {
            Msg::ProgressLoad
        } else if kind == mindos_common::progress::COPY {
            Msg::ProgressCopy
        } else if kind == mindos_common::progress::PREPARE {
            Msg::ProgressPrepare
        } else if kind == mindos_common::progress::UNLOAD {
            Msg::ProgressUnload
        } else {
            Msg::GgufScanProgress
        };
        let style = self.text_style(theme::teal());
        let x = self.left_x();
        let baseline = self.input_baseline(self.screen_h);
        if kind == mindos_common::progress::THINK || total == 0 {
            let elapsed = uptime_ms().saturating_sub(started);
            let dots = ((elapsed / 300) % 3 + 1) as usize;
            let mut text = String::from(tr(label));
            for _ in 0..dots {
                text.push('.');
            }
            let _ = Text::new(&text, Point::new(x, baseline), style.clone()).draw(display);
            if started > 0 {
                let time_x = x
                    + self.metrics.terminal_text_width(tr(label))
                    + self.metrics.terminal_text_width("...  ");
                let units = UptimeUnits {
                    days: tr(Msg::UptimeDays),
                    hours: tr(Msg::UptimeHours),
                    minutes: tr(Msg::UptimeMinutes),
                    seconds: tr(Msg::UptimeSeconds),
                };
                let mut buffer = [0u8; 32];
                let seconds = elapsed / 1000;
                let time = format_uptime_into(seconds, &units, &mut buffer);
                let _ = Text::new(time, Point::new(time_x, baseline), style.clone()).draw(display);
                if console::session_busy() {
                    let hint_x = time_x
                        + self.metrics.terminal_text_width(time)
                        + self.metrics.terminal_text_width("  ");
                    let hint_style = self.text_style(theme::subtext());
                    let hint = if kind == mindos_common::progress::COPY
                        || kind == mindos_common::progress::PREPARE
                    {
                        Msg::CopyWaitHint
                    } else {
                        Msg::ChatStopHint
                    };
                    let _ = Text::new(tr(hint), Point::new(hint_x, baseline), hint_style)
                        .draw(display);
                }
            }
            return;
        }
        let percent = if total > 0 {
            (done.saturating_mul(100) / total).min(100)
        } else {
            0
        };
        let mut text = format!("{} {}: {}%", tr(label), format_size(total), percent);
        if started > 0 {
            let units = UptimeUnits {
                days: tr(Msg::UptimeDays),
                hours: tr(Msg::UptimeHours),
                minutes: tr(Msg::UptimeMinutes),
                seconds: tr(Msg::UptimeSeconds),
            };
            let mut buffer = [0u8; 32];
            let elapsed = uptime_ms().saturating_sub(started) / 1000;
            text.push(' ');
            text.push_str(tr(Msg::ProgressIn));
            text.push(' ');
            text.push_str(format_uptime_into(elapsed, &units, &mut buffer));
        }
        let _ = Text::new(&text, Point::new(x, baseline), style).draw(display);
        if self.custom_session() {
            let hint_x = x
                + self.metrics.terminal_text_width(&text)
                + self.metrics.terminal_text_width("  ");
            let hint_style = self.text_style(theme::subtext());
            let hint = if kind == mindos_common::progress::COPY
                || kind == mindos_common::progress::PREPARE
            {
                Msg::CopyWaitHint
            } else {
                Msg::ChatCancelLoad
            };
            let _ = Text::new(tr(hint), Point::new(hint_x, baseline), hint_style)
                .draw(display);
        }
    }

    fn paint_scan_progress(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        done: u64,
        total: u64,
        started: u64,
    ) {
        let (band_y, band_h) = self.input_band(self.screen_h);
        if band_h == 0 {
            return;
        }
        let width = display.size().width as usize;
        display.fill_background_rect(0, band_y as usize, width, band_h as usize);
        self.draw_progress(
            display,
            done,
            total,
            mindos_common::progress::SCAN,
            started,
        );
        display.flush_rect(0, band_y as usize, width, band_h as usize);
    }

    pub fn paint_header(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        screen_w: i32,
    ) {
        let ram = self.ram_text();
        dashboard::paint_header(
            display,
            self.metrics,
            screen_w,
            self.hover,
            &self.layout,
            self.mode == ConsoleMode::Recovery && self.session.is_none(),
            ram.as_deref(),
        );
    }

    fn ram_text(&self) -> Option<String> {
        if !console::ram_visible() {
            return None;
        }
        let (used, total) = sysinfo::ram_usage();
        Some(format!(
            "{}: {} / {}",
            tr(Msg::RamLabel),
            compact_size(used),
            compact_size(total)
        ))
    }

    pub fn poll_ram(&mut self) {
        let visible = console::ram_visible();
        if visible != self.ram_visible {
            self.ram_visible = visible;
            self.dirty.header = true;
        }
        if !visible {
            return;
        }
        let events = sysinfo::memory_events();
        if events == self.ram_events {
            return;
        }
        self.ram_events = events;
        let text = self.ram_text();
        if text != self.ram_text_cache {
            self.ram_text_cache = text;
            self.dirty.header = true;
        }
    }

    pub fn redraw_header(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        screen_w: i32,
    ) {
        self.paint_header(display, screen_w);
        let height = dashboard::header_height(self.metrics).max(0);
        display.flush_rect(0, 0, screen_w.max(0) as usize, height as usize);
    }

    pub fn redraw_chips(
        &self,
        display: &mut crate::kernel::drivers::display::KernelDisplay,
        region: Rect,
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
        display.fill_background_rect(origin_x, origin_y, caret_w as usize, band_h as usize);
        let prompt_y = self.input_baseline(screen_h);
        if cursor_visible {
            let style = self.text_style(theme::teal());
            let _ = Text::new("_", Point::new(x, prompt_y), style).draw(display);
        } else if let Some(ch) = self.input[self.cursor..].chars().next() {
            let mut buffer = [0u8; 4];
            let style = self.text_style(theme::white());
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
            self.paint_editor(display, screen_h, cursor_visible);
            return;
        }

        if self.dashboard_visible() {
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
            let rows = self.history_rows();
            let start = self.history_start();
            let end = (start + self.capacity).min(rows);
            for i in start..self.history.len().min(end) {
                let line_y =
                    self.term_start_y(screen_h) + ((i - start) as i32 * line_height);
                self.draw_history_line(display, i, &self.history[i], line_y);
            }
            if self.session_live && !self.session_tail.is_empty() && self.history_scroll == 0 {
                let index = self.history.len();
                if index >= start && index < end {
                    let line_y =
                        self.term_start_y(screen_h) + ((index - start) as i32 * line_height);
                    let line = TerminalLine {
                        text: self.session_tail.clone(),
                        color: theme::style_color(self.session_tail_style),
                        continuation: false,
                    };
                    self.draw_history_line(display, index, &line, line_y);
                }
            }
        }

        self.draw_input_row(display, screen_h, cursor_visible);
    }
}
