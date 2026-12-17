use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};

use mindos_common::style::Style;

use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::timer;

const OUTPUT_LIMIT: usize = 64 * 1024;
const DEFAULT_COLUMNS: usize = 80;
const INPUT_HOLD_TIMEOUT_MS: u64 = 3_000;

static CLEAR_REQUESTED: AtomicBool = AtomicBool::new(false);
static RAM_VISIBLE: AtomicBool = AtomicBool::new(true);
static SESSION_BUSY: AtomicBool = AtomicBool::new(false);
static SESSION_INPUT_HOLD: AtomicBool = AtomicBool::new(false);
static INPUT_HOLD_SINCE: AtomicU64 = AtomicU64::new(0);
static SESSION_CANCEL: AtomicU8 = AtomicU8::new(0);
static PROGRESS_DONE: AtomicU64 = AtomicU64::new(0);
static PROGRESS_TOTAL: AtomicU64 = AtomicU64::new(0);
static PROGRESS_KIND: AtomicU64 = AtomicU64::new(0);
static PROGRESS_START: AtomicU64 = AtomicU64::new(0);
static PROGRESS_WAIT: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
struct StyledByte {
    byte: u8,
    style: Style,
}

#[derive(Clone)]
pub struct Line {
    pub text: String,
    pub style: Style,
}

struct ConsoleState {
    buffer: Vec<StyledByte>,
    dropped: u64,
    style: Style,
    columns: usize,
    prompt: String,
    hint: String,
}

static CONSOLE: SpinMutex<ConsoleState> = SpinMutex::new(ConsoleState {
    buffer: Vec::new(),
    dropped: 0,
    style: Style::Text,
    columns: DEFAULT_COLUMNS,
    prompt: String::new(),
    hint: String::new(),
});

pub fn set_style(style: Style) {
    CONSOLE.lock().style = style;
}

pub fn columns() -> usize {
    CONSOLE.lock().columns
}

pub fn set_columns(columns: usize) {
    CONSOLE.lock().columns = columns.max(1);
}

pub fn request_clear() {
    CLEAR_REQUESTED.store(true, Ordering::Release);
}

pub fn take_clear() -> bool {
    CLEAR_REQUESTED.swap(false, Ordering::AcqRel)
}

pub fn set_session_text(prompt: &str, hint: &str) {
    let mut state = CONSOLE.lock();
    state.prompt.clear();
    state.prompt.push_str(prompt);
    state.hint.clear();
    state.hint.push_str(hint);
}

pub fn session_prompt() -> Option<String> {
    let state = CONSOLE.lock();
    (!state.prompt.is_empty()).then(|| state.prompt.clone())
}

pub fn session_hint() -> Option<String> {
    let state = CONSOLE.lock();
    (!state.hint.is_empty()).then(|| state.hint.clone())
}

pub fn session_text_is(prompt: &str, hint: &str) -> bool {
    let state = CONSOLE.lock();
    state.prompt == prompt && state.hint == hint
}

pub fn clear_session_text() {
    let mut state = CONSOLE.lock();
    state.prompt.clear();
    state.hint.clear();
    SESSION_BUSY.store(false, Ordering::Release);
    SESSION_CANCEL.store(0, Ordering::Release);
}

pub fn set_session_busy(busy: bool) {
    SESSION_BUSY.store(busy, Ordering::Release);
}

pub fn session_busy() -> bool {
    SESSION_BUSY.load(Ordering::Acquire)
}

pub fn set_input_hold(hold: bool) {
    SESSION_INPUT_HOLD.store(hold, Ordering::Release);
    if hold {
        INPUT_HOLD_SINCE.store(timer::uptime_ms(), Ordering::Release);
    } else {
        INPUT_HOLD_SINCE.store(0, Ordering::Release);
    }
}

pub fn input_hold() -> bool {
    if !SESSION_INPUT_HOLD.load(Ordering::Acquire) {
        return false;
    }
    let since = INPUT_HOLD_SINCE.load(Ordering::Acquire);
    if since == 0 || timer::uptime_ms().saturating_sub(since) >= INPUT_HOLD_TIMEOUT_MS {
        SESSION_INPUT_HOLD.store(false, Ordering::Release);
        INPUT_HOLD_SINCE.store(0, Ordering::Release);
        return false;
    }
    true
}

pub fn request_session_cancel(exit: bool) {
    SESSION_CANCEL.store(if exit { 2 } else { 1 }, Ordering::Release);
}

pub fn take_session_cancel() -> u8 {
    SESSION_CANCEL.swap(0, Ordering::AcqRel)
}

pub fn set_ram_visible(visible: bool) {
    RAM_VISIBLE.store(visible, Ordering::Release);
}

pub fn ram_visible() -> bool {
    RAM_VISIBLE.load(Ordering::Acquire)
}

pub fn toggle_ram_visible() -> bool {
    !RAM_VISIBLE.fetch_xor(true, Ordering::AcqRel)
}

pub fn set_progress(done: u64, total: u64, kind: u64) {
    if total == u64::MAX {
        set_progress_wait(kind);
        return;
    }
    PROGRESS_WAIT.store(false, Ordering::Release);
    if total == 0 {
        clear_progress();
        return;
    }
    if PROGRESS_TOTAL.load(Ordering::Acquire) == 0 {
        PROGRESS_START.store(timer::uptime_ms(), Ordering::Release);
    }
    PROGRESS_KIND.store(kind, Ordering::Release);
    PROGRESS_DONE.store(done.min(total), Ordering::Release);
    PROGRESS_TOTAL.store(total, Ordering::Release);
}

pub fn set_progress_wait(kind: u64) {
    PROGRESS_START.store(timer::uptime_ms(), Ordering::Release);
    PROGRESS_DONE.store(0, Ordering::Release);
    PROGRESS_TOTAL.store(0, Ordering::Release);
    PROGRESS_KIND.store(kind, Ordering::Release);
    PROGRESS_WAIT.store(true, Ordering::Release);
}

pub fn progress_active() -> bool {
    PROGRESS_WAIT.load(Ordering::Acquire) || PROGRESS_TOTAL.load(Ordering::Acquire) != 0
}

pub fn progress() -> Option<(u64, u64, u64, u64)> {
    if PROGRESS_WAIT.load(Ordering::Acquire) {
        return Some((
            0,
            0,
            PROGRESS_KIND.load(Ordering::Acquire),
            PROGRESS_START.load(Ordering::Acquire),
        ));
    }
    let total = PROGRESS_TOTAL.load(Ordering::Acquire);
    if total == 0 {
        return None;
    }
    Some((
        PROGRESS_DONE.load(Ordering::Acquire).min(total),
        total,
        PROGRESS_KIND.load(Ordering::Acquire),
        PROGRESS_START.load(Ordering::Acquire),
    ))
}

pub fn clear_progress() {
    PROGRESS_TOTAL.store(0, Ordering::Release);
    PROGRESS_DONE.store(0, Ordering::Release);
    PROGRESS_KIND.store(0, Ordering::Release);
    PROGRESS_START.store(0, Ordering::Release);
    PROGRESS_WAIT.store(false, Ordering::Release);
}

pub fn write(bytes: &[u8]) -> usize {
    let mut state = CONSOLE.lock();
    let room = OUTPUT_LIMIT.saturating_sub(state.buffer.len());
    let accepted = core::cmp::min(room, bytes.len());
    let style = state.style;
    for byte in &bytes[..accepted] {
        state.buffer.push(StyledByte {
            byte: *byte,
            style,
        });
    }
    state.dropped = state.dropped.saturating_add((bytes.len() - accepted) as u64);
    accepted
}

pub fn drain_lines() -> Vec<Line> {
    let mut state = CONSOLE.lock();
    let mut lines = Vec::new();
    let mut current = Vec::new();
    let mut style = state.style;
    let mut consumed = 0usize;
    for (index, item) in state.buffer.iter().enumerate() {
        match item.byte {
            b'\n' => {
                let line_style = if current.is_empty() { item.style } else { style };
                lines.push(Line {
                    text: String::from_utf8_lossy(&current).into_owned(),
                    style: line_style,
                });
                current.clear();
                consumed = index + 1;
            }
            b'\r' => {}
            value => {
                if current.is_empty() {
                    style = item.style;
                }
                current.push(value);
            }
        }
    }
    if consumed > 0 {
        state.buffer.drain(..consumed);
    }
    lines
}

pub fn tail_line() -> Line {
    let state = CONSOLE.lock();
    let mut text = Vec::new();
    let mut style = state.style;
    let mut first = true;
    for item in &state.buffer {
        if item.byte == b'\r' {
            continue;
        }
        if first {
            style = item.style;
            first = false;
        }
        text.push(item.byte);
    }
    Line {
        text: String::from_utf8_lossy(&text).into_owned(),
        style,
    }
}

pub fn take_tail() -> Line {
    let mut state = CONSOLE.lock();
    let buffer = core::mem::take(&mut state.buffer);
    let mut text = Vec::new();
    let mut style = state.style;
    let mut first = true;
    for item in buffer {
        if item.byte == b'\r' {
            continue;
        }
        if first {
            style = item.style;
            first = false;
        }
        text.push(item.byte);
    }
    Line {
        text: String::from_utf8_lossy(&text).into_owned(),
        style,
    }
}

fn parse_lines(buffer: &[StyledByte]) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut current = Vec::new();
    let mut style = Style::Text;
    for item in buffer {
        match item.byte {
            b'\n' => {
                let line_style = if current.is_empty() { item.style } else { style };
                lines.push(Line {
                    text: String::from_utf8_lossy(&current).into_owned(),
                    style: line_style,
                });
                current.clear();
            }
            b'\r' => {}
            value => {
                if current.is_empty() {
                    style = item.style;
                }
                current.push(value);
            }
        }
    }
    if !current.is_empty() {
        lines.push(Line {
            text: String::from_utf8_lossy(&current).into_owned(),
            style,
        });
    }
    lines
}

pub fn flush_lines() -> Vec<Line> {
    let mut state = CONSOLE.lock();
    let buffer = core::mem::take(&mut state.buffer);
    let split = buffer
        .iter()
        .rposition(|item| item.byte == b'\n')
        .map_or(0, |index| index + 1);
    let tail = &buffer[split..];
    if !tail.is_empty() && tail[0].style == Style::Command {
        state.buffer.extend_from_slice(tail);
        parse_lines(&buffer[..split])
    } else {
        parse_lines(&buffer)
    }
}

pub fn flush_lines_all() -> Vec<Line> {
    let buffer = {
        let mut state = CONSOLE.lock();
        core::mem::take(&mut state.buffer)
    };
    parse_lines(&buffer)
}

pub fn reset() {
    let mut state = CONSOLE.lock();
    state.buffer.clear();
    state.dropped = 0;
    state.style = Style::Text;
}
