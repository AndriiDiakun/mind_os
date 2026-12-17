use alloc::string::String;
use alloc::vec;
use mindos_common::budget::{ChunkSize, YieldBudget};
use mindos_common::command;
use mindos_common::errno::ENOENT;
use mindos_common::format::{format_uptime_into, UptimeUnits};
use mindos_common::i18n::{text, Lang, Msg};
use mindos_common::listing::{layout_rows, Item, Items, RowKind};
use mindos_common::progress as progress_kind;
use mindos_common::report::Decoder;
use mindos_common::style::Style;

use crate::{
    chdir, cancel, close, drive as switch_drive, getcwd, info, lseek, mkdir as sys_mkdir, mmap,
    munmap, open, progress, progress_wait, read, readdir, reserve, rmdir as sys_rmdir, set_lang,
    set_prompt,
    unlink, uptime_ms, write as sys_write, yield_now, Busy, DIRENT_HEADER, INFO_CPU, INFO_DRIVES,
    INFO_MEM, LANG_EN, LANG_UK, O_CREAT, O_RDONLY, O_STREAM, O_TRUNC, O_WRONLY, PROT_READ,
    PROT_WRITE,
};

use super::output;

const PATH_LIMIT: usize = 1024;
const DIR_BUFFER_SIZE: usize = 64 * 1024;
const DIR_ENTRY_LIMIT: usize = 1024;
const OFFSET_AREA: usize = DIR_ENTRY_LIMIT * 4;
const DIRENT_SCRATCH: usize = 1024;
const CAT_CHUNK: usize = 256;
const COPY_CHUNK: usize = 64 * 1024;
const RESERVE_MIN: u64 = 1 << 20;
const RESERVE_MAX: u64 = 8 << 20;
const YIELD_BYTES: u64 = 4 * 1024 * 1024;
const YIELD_MS: u64 = 20;
const STAGE_TARGET_MS: u64 = 16;
const SLOW_COPY_MS: u64 = 2_000;
const SLOW_COPY_DETAIL_MS: u64 = 5_000;

enum CopyFailure {
    Cancelled,
    Code(i64),
}
const REPORT_SIZE: usize = 16 * 1024;

fn read_u32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn read_u64(bytes: &[u8]) -> u64 {
    u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ])
}

struct DirListing<'a> {
    data: &'a [u8],
    count: usize,
}

impl Items for DirListing<'_> {
    fn len(&self) -> usize {
        self.count
    }

    fn item(&self, index: usize) -> Item<'_> {
        let offset = read_u32(&self.data[index * 4..index * 4 + 4]) as usize;
        let record = &self.data[offset..];
        let name_len = read_u32(&record[..4]) as usize;
        let is_dir = record[4] != 0;
        let size = read_u64(&record[8..16]);
        let name = core::str::from_utf8(&record[DIRENT_HEADER..DIRENT_HEADER + name_len])
            .unwrap_or("?");
        Item {
            name,
            is_dir,
            size,
        }
    }
}

fn collect(fd: u64, data: &mut [u8]) -> Result<usize, i64> {
    let mut scratch = [0u8; DIRENT_SCRATCH];
    let mut count = 0usize;
    let mut cursor = OFFSET_AREA;
    loop {
        let result = readdir(fd, &mut scratch);
        if result == 0 {
            break;
        }
        if result < 0 {
            return Err(result);
        }
        let length = result as usize;
        if length < DIRENT_HEADER {
            break;
        }
        let name_len = read_u32(&scratch[..4]) as usize;
        let record_len = DIRENT_HEADER + name_len;
        if record_len > length {
            break;
        }
        if count >= DIR_ENTRY_LIMIT || cursor + record_len > data.len() {
            break;
        }
        let offset = count * 4;
        data[offset..offset + 4].copy_from_slice(&(cursor as u32).to_le_bytes());
        data[cursor..cursor + record_len].copy_from_slice(&scratch[..record_len]);
        cursor += record_len;
        count += 1;
    }
    Ok(count)
}

pub fn ls(rest: &str, lang: Lang) {
    let target = if rest.is_empty() { "." } else { rest };
    let fd = open(target, O_RDONLY);
    if fd < 0 {
        output::error("ls", fd, lang);
        return;
    }
    let mut path_buf = [0u8; PATH_LIMIT];
    let display = if target == "." {
        let count = getcwd(&mut path_buf);
        if count > 0 {
            core::str::from_utf8(&path_buf[..count as usize]).unwrap_or(target)
        } else {
            target
        }
    } else {
        target
    };
    output::prefixed(Style::Title, Msg::DirTitlePrefix, display, lang);

    let base = mmap(0, DIR_BUFFER_SIZE as u64, PROT_READ | PROT_WRITE);
    if base <= 0 {
        let _ = close(fd as u64);
        output::error("ls", base, lang);
        return;
    }
    let data = unsafe { core::slice::from_raw_parts_mut(base as *mut u8, DIR_BUFFER_SIZE) };
    let collected = collect(fd as u64, data);
    let _ = close(fd as u64);
    match collected {
        Ok(0) => output::message(Style::Hint, Msg::EmptyDir, lang),
        Ok(count) => {
            let listing = DirListing {
                data: &data[..],
                count,
            };
            let width = crate::term_columns() as usize;
            layout_rows(&listing, width, |text, kind| {
                let style = match kind {
                    RowKind::Dir => Style::Dir,
                    RowKind::File => Style::Text,
                };
                output::line(style, text);
            });
        }
        Err(code) => output::error("ls", code, lang),
    }
    let _ = munmap(base as u64, DIR_BUFFER_SIZE as u64);
}

pub fn cd(rest: &str, lang: Lang) {
    let target = if rest.is_empty() { "\\" } else { rest };
    let result = chdir(target);
    if result < 0 {
        output::error("cd", result, lang);
        return;
    }
    let mut path = [0u8; PATH_LIMIT];
    let count = getcwd(&mut path);
    if count < 0 {
        output::error("cd", count, lang);
        return;
    }
    if let Ok(text) = core::str::from_utf8(&path[..count as usize]) {
        output::line(Style::Dir, text);
    }
}

pub fn pwd(lang: Lang) {
    let mut path = [0u8; PATH_LIMIT];
    let count = getcwd(&mut path);
    if count < 0 {
        output::error("pwd", count, lang);
        return;
    }
    if let Ok(text) = core::str::from_utf8(&path[..count as usize]) {
        output::prefixed(Style::Dir, Msg::CurrentPathPrefix, text, lang);
    }
}

pub fn cat(rest: &str, lang: Lang) {
    if rest.is_empty() {
        output::message(Style::Error, Msg::UsageCat, lang);
        return;
    }
    let fd = open(rest, O_RDONLY);
    if fd < 0 {
        output::error("cat", fd, lang);
        return;
    }
    output::prefixed(Style::Title, Msg::CatHeaderPrefix, rest, lang);
    crate::set_style(Style::Text as u8);
    let mut buffer = [0u8; CAT_CHUNK];
    let mut total = 0usize;
    let mut failed = false;
    loop {
        let count = read(fd as u64, &mut buffer);
        if count == 0 {
            break;
        }
        if count < 0 {
            output::error("cat", count, lang);
            failed = true;
            break;
        }
        let count = count as usize;
        total += count;
        sys_write(1, &buffer[..count]);
    }
    let _ = close(fd as u64);
    if total == 0 && !failed {
        output::message(Style::Hint, Msg::EmptyFile, lang);
    }
}

fn has_extension(path: &str) -> bool {
    let name = path
        .rsplit(|ch| ch == '\\' || ch == '/')
        .next()
        .unwrap_or(path);
    name.contains('.')
}

pub fn savelog(lang: Lang) {
    let result = crate::savelog();
    if result < 0 {
        output::error("savelog", result, lang);
        return;
    }
    output::message(Style::Success, Msg::BootLogSaved, lang);
}

pub fn launch(path: &str) -> i64 {
    let pid = spawn_path(path);
    if pid < 0 {
        return pid;
    }
    crate::wait(pid as u64)
}

pub fn launch_args(path: &str, args: &str) -> i64 {
    let pid = spawn_path_args(path, args);
    if pid < 0 {
        return pid;
    }
    crate::wait(pid as u64)
}

fn spawn_path(path: &str) -> i64 {
    spawn_path_args(path, "")
}

fn spawn_path_args(path: &str, args: &str) -> i64 {
    let first = crate::spawn_args(path, args);
    if first >= 0 {
        return first;
    }
    if first != -(ENOENT as i64) || has_extension(path) {
        return first;
    }
    let bytes = path.as_bytes();
    let mut buffer = [0u8; PATH_LIMIT + 4];
    if bytes.len() + 4 > buffer.len() {
        return first;
    }
    buffer[..bytes.len()].copy_from_slice(bytes);
    buffer[bytes.len()..bytes.len() + 4].copy_from_slice(b".elf");
    let Ok(candidate) = core::str::from_utf8(&buffer[..bytes.len() + 4]) else {
        return first;
    };
    crate::spawn_args(candidate, args)
}

pub fn run(rest: &str, lang: Lang) {
    let path = rest.trim();
    if path.is_empty() {
        output::message(Style::Error, Msg::UsageRun, lang);
        return;
    }
    let result = launch(path);
    if result < 0 {
        output::error("run", result, lang);
        return;
    }
    if result != 0 {
        output::status(Msg::UserExitPrefix, result, lang);
    }
}

pub fn chat(rest: &str, lang: Lang) {
    let model = rest.trim();
    if model.is_empty() {
        output::message(Style::Error, Msg::UsageChat, lang);
        return;
    }
    let result = launch_args("CHAT.ELF", model);
    if result < 0 {
        output::error("chat", result, lang);
        return;
    }
    if result != 0 {
        output::status(Msg::UserExitPrefix, result, lang);
    }
}

pub fn edit(rest: &str, lang: Lang) {
    let target = rest.trim();
    if target.is_empty() {
        output::message(Style::Error, Msg::UsageEdit, lang);
        return;
    }
    let result = crate::edit(target);
    if result < 0 {
        output::error("edit", result, lang);
    }
}

pub fn ram(rest: &str, lang: Lang) {
    let value = match rest.trim() {
        "" | "toggle" => 2,
        "on" => 1,
        "off" => 0,
        _ => {
            output::message(Style::Error, Msg::UsageRam, lang);
            return;
        }
    };
    let result = crate::ram_indicator(value);
    if result < 0 {
        output::error("ram", result, lang);
        return;
    }
    let message = if result == 1 { Msg::RamOn } else { Msg::RamOff };
    output::message(Style::Success, message, lang);
}

pub fn write(rest: &str, lang: Lang) {
    let (name, body) = command::split_quoted(rest);
    if name.is_empty() {
        output::message(Style::Error, Msg::UsageWrite, lang);
        return;
    }
    let body = body
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(body);
    let fd = open(name, O_WRONLY | O_CREAT | O_TRUNC);
    if fd < 0 {
        output::error("write", fd, lang);
        return;
    }
    let written = sys_write(fd as u64, body.as_bytes());
    if written < 0 {
        let _ = close(fd as u64);
        output::error("write", written, lang);
        return;
    }
    let newline = sys_write(fd as u64, b"\n");
    let closed = close(fd as u64);
    if newline < 0 {
        output::error("write", newline, lang);
        return;
    }
    if closed < 0 {
        output::error("write", closed, lang);
        return;
    }
    output::prefixed(Style::Success, Msg::WriteOkPrefix, name, lang);
}

pub fn copy(rest: &str, lang: Lang) {
    let (source, rest) = command::split_quoted(rest);
    let (rest, force) = strip_force(rest);
    let destination = rest.trim();
    let destination = destination
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(destination);
    if source.is_empty() || destination.is_empty() {
        output::message(Style::Error, Msg::UsageCopy, lang);
        return;
    }
    let Some(destination) = destination_path(source, destination) else {
        output::message(Style::Error, Msg::UsageCopy, lang);
        return;
    };
    if same_target(source, &destination) {
        output::message(Style::Error, Msg::SameFile, lang);
        return;
    }
    if !force && exists(&destination) && !confirm_overwrite(&destination, lang) {
        output::message(Style::Hint, Msg::OverwriteDeclined, lang);
        return;
    }
    match copy_file(source, &destination) {
        Ok((copied, timing)) => {
            let mut message = String::from(text(Msg::CopyOk, lang));
            message.push(' ');
            message.push_str(source);
            message.push_str(" -> ");
            message.push_str(&destination);
            output::line(Style::Success, &message);
            print_copy_timing(copied, &timing, lang);
        }
        Err(CopyFailure::Cancelled) => {
            output::message(Style::Hint, Msg::CopyCancelled, lang)
        }
        Err(CopyFailure::Code(code)) => output::error("cp", code, lang),
    }
}

pub fn move_file(rest: &str, lang: Lang) {
    let (source, rest) = command::split_quoted(rest);
    let (rest, force) = strip_force(rest);
    let destination = rest.trim();
    let destination = destination
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(destination);
    if source.is_empty() || destination.is_empty() {
        output::message(Style::Error, Msg::UsageMove, lang);
        return;
    }
    let Some(destination) = destination_path(source, destination) else {
        output::message(Style::Error, Msg::UsageMove, lang);
        return;
    };
    if same_target(source, &destination) {
        output::message(Style::Error, Msg::SameFile, lang);
        return;
    }
    if !force && exists(&destination) && !confirm_overwrite(&destination, lang) {
        output::message(Style::Hint, Msg::OverwriteDeclined, lang);
        return;
    }
    match copy_file(source, &destination) {
        Ok((copied, timing)) => {
            let removed = unlink(source);
            if removed < 0 {
                output::error("mv", removed, lang);
                return;
            }
            let mut message = String::from(text(Msg::MoveOk, lang));
            message.push(' ');
            message.push_str(source);
            message.push_str(" -> ");
            message.push_str(&destination);
            output::line(Style::Success, &message);
            print_copy_timing(copied, &timing, lang);
        }
        Err(CopyFailure::Cancelled) => {
            output::message(Style::Hint, Msg::CopyCancelled, lang);
        }
        Err(CopyFailure::Code(code)) => output::error("mv", code, lang),
    }
}

fn destination_path(source: &str, destination: &str) -> Option<String> {
    let name = source_name(source)?;
    if !is_directory(destination) {
        return Some(String::from(destination));
    }
    let mut path = String::from(destination);
    if !path.ends_with('\\') && !path.ends_with('/') && !path.ends_with(':') {
        path.push('\\');
    }
    path.push_str(name);
    Some(path)
}

fn source_name(source: &str) -> Option<&str> {
    let trimmed = source.trim_end_matches(['\\', '/']);
    let name = trimmed.rsplit(['\\', '/']).next()?;
    let name = name.rsplit(':').next()?;
    (!name.is_empty()).then_some(name)
}

fn is_directory(path: &str) -> bool {
    if path.len() == 2 && path.ends_with(':') {
        return true;
    }
    let fd = open(path, O_RDONLY);
    if fd < 0 {
        return false;
    }
    let mut scratch = [0u8; DIRENT_SCRATCH];
    let result = readdir(fd as u64, &mut scratch);
    let _ = close(fd as u64);
    result >= 0
}

fn exists(path: &str) -> bool {
    let fd = open(path, O_RDONLY);
    if fd < 0 {
        return false;
    }
    let _ = close(fd as u64);
    true
}

fn strip_force(rest: &str) -> (&str, bool) {
    let text = rest.trim_end();
    for flag in ["-y", "--yes"] {
        if let Some(head) = text.strip_suffix(flag) {
            if head.ends_with(' ') || head.ends_with('\t') {
                return (head.trim_end(), true);
            }
        }
    }
    (text, false)
}

fn confirm_overwrite(path: &str, lang: Lang) -> bool {
    output::message(Style::Hint, Msg::OverwriteAsk, lang);
    output::line(Style::Hint, path);
    output::message(Style::Hint, Msg::OverwriteChoice, lang);
    let _ = set_prompt("> ", "");
    let mut buffer = [0u8; 16];
    let confirmed = loop {
        let count = read(0, &mut buffer);
        if count > 0 {
            let answer = core::str::from_utf8(&buffer[..count as usize]).unwrap_or("");
            let answer = answer.trim_matches(|ch: char| matches!(ch, '\r' | '\n' | ' ' | '\t'));
            break answer.starts_with('1')
                || answer.eq_ignore_ascii_case("y")
                || answer.starts_with('т')
                || answer.starts_with('Т');
        }
        if count < 0 {
            break false;
        }
        yield_now();
    };
    let _ = set_prompt("mind> ", "");
    confirmed
}

fn same_target(source: &str, destination: &str) -> bool {
    if source.eq_ignore_ascii_case(destination) {
        return true;
    }
    let cwd = current_dir();
    canonical(source, &cwd) == canonical(destination, &cwd)
}

fn current_dir() -> String {
    let mut buffer = [0u8; PATH_LIMIT];
    let count = getcwd(&mut buffer);
    if count <= 0 {
        return String::new();
    }
    let text = core::str::from_utf8(&buffer[..count as usize]).unwrap_or("");
    String::from(text)
}

fn canonical(path: &str, cwd: &str) -> String {
    let mut full = String::new();
    let absolute = path.len() >= 2 && path.as_bytes()[1] == b':';
    if !absolute {
        full.push_str(cwd);
    }
    full.push_str(path);
    let bytes = full.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'\\' || byte == b'/' {
            if !out.ends_with('\\') {
                out.push('\\');
            }
            index += 1;
        } else if byte == b'.'
            && (index + 1 == bytes.len() || bytes[index + 1] == b'\\' || bytes[index + 1] == b'/')
            && (out.is_empty() || out.ends_with('\\'))
        {
            index += 1;
        } else {
            out.push(byte.to_ascii_uppercase() as char);
            index += 1;
        }
    }
    while out.ends_with('\\') && out.len() > 3 {
        out.pop();
    }
    out
}

fn copy_file(source: &str, destination: &str) -> Result<(u64, CopyTiming), CopyFailure> {
    let _busy = Busy::new();
    let started = uptime_ms();
    let _ = progress_wait(progress_kind::PREPARE);
    let mark = uptime_ms();
    let src = open(source, O_RDONLY);
    if src < 0 {
        let _ = progress(0, 0, 0);
        return Err(CopyFailure::Code(src));
    }
    let total = lseek(src as u64, 0, 2);
    let _ = lseek(src as u64, 0, 0);
    let total = if total > 0 { total as u64 } else { 0 };
    let open_ms = uptime_ms().saturating_sub(mark);
    if total > 0 {
        let _ = progress(0, total, progress_kind::PREPARE);
    }
    let mark = uptime_ms();
    let dst = open(destination, O_WRONLY | O_CREAT | O_TRUNC | O_STREAM);
    if dst < 0 {
        let _ = close(src as u64);
        let _ = progress(0, 0, 0);
        return Err(CopyFailure::Code(dst));
    }
    let mut cancelled = false;
    let mut percent = 0u64;
    if total > 0 {
        let mut reserved = 0u64;
        let mut step = ChunkSize::new(RESERVE_MIN as usize, RESERVE_MAX as usize);
        while reserved < total {
            if cancel() != 0 {
                cancelled = true;
                break;
            }
            let mark = uptime_ms();
            let next = reserved.saturating_add(step.size() as u64).min(total);
            if reserve(dst as u64, next) < 0 {
                break;
            }
            reserved = next;
            step.settle(uptime_ms().saturating_sub(mark), STAGE_TARGET_MS);
            let next = reserved.saturating_mul(100) / total;
            if next != percent {
                percent = next;
                let _ = progress(reserved, total, progress_kind::PREPARE);
            }
            yield_now();
        }
    }
    let prepare_ms = uptime_ms().saturating_sub(mark);
    if total > 0 {
        percent = 0;
        let _ = progress(0, total, progress_kind::COPY);
    }
    let mut buffer = vec![0u8; COPY_CHUNK];
    let mut copied = 0u64;
    let mut failed = None;
    let mut read_ms = 0u64;
    let mut write_ms = 0u64;
    let mut yield_budget = YieldBudget::new(YIELD_BYTES, YIELD_MS);
    yield_budget.start(uptime_ms());
    loop {
        if cancelled {
            break;
        }
        if cancel() != 0 {
            cancelled = true;
            break;
        }
        let mark = uptime_ms();
        let count = read(src as u64, &mut buffer);
        read_ms += uptime_ms().saturating_sub(mark);
        if count == 0 {
            break;
        }
        if count < 0 {
            failed = Some(count);
            break;
        }
        let count = count as usize;
        let mut offset = 0usize;
        let mark = uptime_ms();
        while offset < count {
            let written = sys_write(dst as u64, &buffer[offset..count]);
            if written <= 0 {
                failed = Some(written);
                break;
            }
            offset += written as usize;
        }
        write_ms += uptime_ms().saturating_sub(mark);
        if failed.is_some() {
            break;
        }
        copied += count as u64;
        if total > 0 {
            let next = copied.saturating_mul(100) / total;
            if next != percent {
                percent = next;
                let _ = progress(copied, total, progress_kind::COPY);
            }
        }
        if yield_budget.tick(uptime_ms(), count as u64) {
            yield_now();
        }
    }
    let src_close = close(src as u64);
    let dst_close = close(dst as u64);
    let _ = progress(0, 0, 0);
    let failure = if cancelled {
        Some(CopyFailure::Cancelled)
    } else if let Some(code) = failed {
        Some(CopyFailure::Code(code))
    } else if dst_close < 0 {
        Some(CopyFailure::Code(dst_close))
    } else {
        None
    };
    if let Some(failure) = failure {
        let _ = unlink(destination);
        return Err(failure);
    }
    if src_close < 0 {
        return Err(CopyFailure::Code(src_close));
    }
    Ok((
        copied,
        CopyTiming {
            total_ms: uptime_ms().saturating_sub(started),
            open_ms,
            prepare_ms,
            read_ms,
            write_ms,
        },
    ))
}

struct CopyTiming {
    total_ms: u64,
    open_ms: u64,
    prepare_ms: u64,
    read_ms: u64,
    write_ms: u64,
}

fn print_copy_timing(copied: u64, timing: &CopyTiming, lang: Lang) {
    if timing.total_ms < SLOW_COPY_MS || copied == 0 {
        return;
    }
    let mut size_buf = [0u8; 20];
    let size = mindos_common::format::format_size_into(copied, &mut size_buf);
    let mut time_buf = [0u8; 32];
    let units = UptimeUnits {
        days: text(Msg::UptimeDays, lang),
        hours: text(Msg::UptimeHours, lang),
        minutes: text(Msg::UptimeMinutes, lang),
        seconds: text(Msg::UptimeSeconds, lang),
    };
    let time = format_uptime_into(timing.total_ms / 1000, &units, &mut time_buf);
    let per_second = copied.saturating_mul(1000) / timing.total_ms.max(1);
    let mut line = String::from("  ");
    line.push_str(size);
    line.push(' ');
    line.push_str(text(Msg::CopyStatIn, lang));
    line.push(' ');
    line.push_str(time);
    line.push_str(" (");
    push_rate(&mut line, per_second);
    line.push(')');
    output::line(Style::Hint, &line);
    if timing.total_ms < SLOW_COPY_DETAIL_MS {
        return;
    }
    let mut detail = String::from("  ");
    detail.push_str(text(Msg::CopyStatOpen, lang));
    detail.push(' ');
    push_seconds(&mut detail, timing.open_ms);
    detail.push_str(", ");
    detail.push_str(text(Msg::CopyStatPrepare, lang));
    detail.push(' ');
    push_seconds(&mut detail, timing.prepare_ms);
    detail.push_str(", ");
    detail.push_str(text(Msg::CopyStatRead, lang));
    detail.push(' ');
    push_seconds(&mut detail, timing.read_ms);
    detail.push_str(", ");
    detail.push_str(text(Msg::CopyStatWrite, lang));
    detail.push(' ');
    push_seconds(&mut detail, timing.write_ms);
    output::line(Style::Hint, &detail);
}

fn push_seconds(line: &mut String, ms: u64) {
    let tenths = ms / 100;
    push_number(line, tenths / 10);
    line.push('.');
    push_number(line, tenths % 10);
    line.push_str(" s");
}

fn push_rate(line: &mut String, bytes_per_second: u64) {
    let kb = bytes_per_second / 1024;
    if kb >= 1024 {
        let whole = kb / 1024;
        let tenth = (kb % 1024) * 10 / 1024;
        push_number(line, whole);
        line.push('.');
        push_number(line, tenth);
        line.push_str(" MB/s");
    } else {
        push_number(line, kb);
        line.push_str(" KB/s");
    }
}

fn push_number(line: &mut String, value: u64) {
    let mut digits = [0u8; 20];
    let mut count = 0;
    let mut left = value;
    loop {
        digits[count] = (left % 10) as u8;
        left /= 10;
        count += 1;
        if left == 0 || count == digits.len() {
            break;
        }
    }
    while count > 0 {
        count -= 1;
        line.push((b'0' + digits[count]) as char);
    }
}

pub fn mkdir(rest: &str, lang: Lang) {
    if rest.is_empty() {
        output::message(Style::Error, Msg::UsageMkdir, lang);
        return;
    }
    let result = sys_mkdir(rest);
    if result < 0 {
        output::error("mkdir", result, lang);
        return;
    }
    output::prefixed(Style::Success, Msg::MkdirOkPrefix, rest, lang);
}

pub fn rm(rest: &str, lang: Lang) {
    if rest.is_empty() {
        output::message(Style::Error, Msg::UsageRm, lang);
        return;
    }
    let result = unlink(rest);
    if result < 0 {
        output::error("rm", result, lang);
        return;
    }
    output::prefixed(Style::Success, Msg::RmOkPrefix, rest, lang);
}

pub fn rmdir(rest: &str, lang: Lang) {
    let target = rest.trim();
    if target.is_empty() {
        output::message(Style::Error, Msg::UsageRmdir, lang);
        return;
    }
    let result = sys_rmdir(target);
    if result < 0 {
        output::error("rmdir", result, lang);
        return;
    }
    output::prefixed(Style::Success, Msg::RmdirOkPrefix, target, lang);
}

fn report(context: &str, lang: Lang, fill: impl FnOnce(&mut [u8]) -> i64) {
    let base = mmap(0, REPORT_SIZE as u64, PROT_READ | PROT_WRITE);
    if base <= 0 {
        output::error(context, base, lang);
        return;
    }
    let data = unsafe { core::slice::from_raw_parts_mut(base as *mut u8, REPORT_SIZE) };
    let count = fill(data);
    if count < 0 {
        output::error(context, count, lang);
    } else {
        for (style, text) in Decoder::new(&data[..count as usize]) {
            output::line(style, text);
        }
    }
    let _ = munmap(base as u64, REPORT_SIZE as u64);
}

pub fn drives(lang: Lang) {
    report("drives", lang, |buffer| info(INFO_DRIVES, buffer));
}

pub fn drive(rest: &str, lang: Lang) {
    let mut parts = rest.split_whitespace();
    let Some(raw) = parts.next() else {
        output::message(Style::Error, Msg::UsageDrive, lang);
        return;
    };
    let Some(id) = command::parse_drive_id(raw) else {
        output::message(Style::Error, Msg::BadDriveNumber, lang);
        return;
    };
    let number = match parts.next() {
        Some(raw) => match raw.parse::<u32>() {
            Ok(number) => Some(number),
            Err(_) => {
                output::message(Style::Error, Msg::BadPartitionNumber, lang);
                return;
            }
        },
        None => None,
    };
    if parts.next().is_some() {
        output::message(Style::Error, Msg::UsageDrive, lang);
        return;
    }
    report("drive", lang, |buffer| switch_drive(id, number, buffer));
}

pub fn mem(lang: Lang) {
    report("mem", lang, |buffer| info(INFO_MEM, buffer));
}

pub fn cpu(lang: Lang) {
    report("cpu", lang, |buffer| info(INFO_CPU, buffer));
}

pub fn uptime(lang: Lang) {
    let units = UptimeUnits {
        days: text(Msg::UptimeDays, lang),
        hours: text(Msg::UptimeHours, lang),
        minutes: text(Msg::UptimeMinutes, lang),
        seconds: text(Msg::UptimeSeconds, lang),
    };
    let mut buffer = [0u8; 64];
    let value = format_uptime_into(uptime_ms() / 1000, &units, &mut buffer);
    output::prefixed(Style::Dir, Msg::UptimePrefix, value, lang);
}

pub fn lang(rest: &str, lang: &mut Lang) {
    let argument = rest.trim();
    if argument.is_empty() {
        output::message(Style::Success, Msg::LangNow, *lang);
        return;
    }
    if argument.eq_ignore_ascii_case("en") {
        let _ = set_lang(LANG_EN);
        *lang = Lang::En;
        output::message(Style::Success, Msg::LangNow, *lang);
    } else if argument.eq_ignore_ascii_case("uk") {
        let _ = set_lang(LANG_UK);
        *lang = Lang::Uk;
        output::message(Style::Success, Msg::LangNow, *lang);
    } else {
        output::message(Style::Error, Msg::BadLang, *lang);
    }
}
