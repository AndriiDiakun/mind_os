#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

use mindlm_core::gguf::{Gguf, TensorType};
use mindlm_core::model::{Config, Model, ModelError};
use mindlm_core::quant::{set_int8_kinds, set_level, Level};
use mindlm_core::sampler::Sampler;
use mindlm_core::tokenizer::Tokenizer;
use mindos_common::chat_log::{extract_log_option, format_turn, TurnLog};
use mindos_common::errno::{text_for, ENOENT};
use mindos_common::format::format_size_into;
use mindos_common::i18n::{text, Lang, Msg};
use mindos_common::progress as progress_kind;
use mindos_common::style::Style;
use mindos_user::mapping::{MappedFile, CANCELLED};
use mindos_user::model_meta::{check_model, MetadataError};
use mindos_user::{
    args, available_bytes, cancel, clear_screen, close, exit, lang as kernel_lang, open, print,
    println, progress, progress_wait, read, set_busy, set_prompt, set_style, term_columns, uptime_ms,
    write, yield_now, Busy, LANG_UK, O_CREAT, O_TRUNC, O_WRONLY,
};

const CAPACITY_LIMIT: usize = 2048;
const CAPACITY_MIN: usize = 256;
const KV_RESERVE: u64 = 32 * 1024 * 1024;
const LINE: usize = 256;
const ARG_LINE: usize = 1024;
const AI_INDENT: usize = 4;
const MIN_REPLY: usize = 16;
const REPEAT_PENALTY: f32 = 1.3;
const REPEAT_LAST_N: usize = 96;

static CANCEL_CODE: AtomicU64 = AtomicU64::new(0);

enum ReadResult {
    Line(usize),
    Exit,
    Closed,
}

fn current_lang() -> Lang {
    if kernel_lang() == LANG_UK {
        Lang::Uk
    } else {
        Lang::En
    }
}

fn read_line(buffer: &mut [u8]) -> ReadResult {
    loop {
        if observe_cancel() == 2 {
            return ReadResult::Exit;
        }
        let count = read(0, buffer);
        if count > 0 {
            if observe_cancel() == 2 {
                return ReadResult::Exit;
            }
            return ReadResult::Line(count as usize);
        }
        if count < 0 {
            return ReadResult::Closed;
        }
        yield_now();
    }
}

fn trim(bytes: &[u8]) -> &str {
    core::str::from_utf8(bytes)
        .unwrap_or("")
        .trim_matches(|ch: char| matches!(ch, '\r' | '\n' | ' ' | '\t'))
}

fn has_extension(path: &str) -> bool {
    let name = path
        .rsplit(|ch| ch == '\\' || ch == '/')
        .next()
        .unwrap_or(path);
    name.contains('.')
}

fn split_last(text: &str) -> Option<(&str, &str)> {
    let text = text.trim();
    let index = text.rfind(|ch: char| ch.is_whitespace())?;
    Some((text[..index].trim_end(), text[index..].trim_start()))
}

struct ChatArgs {
    model: String,
    verbose: bool,
    max_tokens: Option<usize>,
    ids: bool,
    log: Option<String>,
}

fn parse_args(raw: &str) -> ChatArgs {
    let (without_log, log) = extract_log_option(raw);
    let mut rest = without_log.trim();
    let mut verbose = false;
    let mut max_tokens = None;
    let mut ids = false;
    loop {
        let trimmed = rest.trim();
        if let Some(prefix) = trimmed.strip_prefix("-v ") {
            verbose = true;
            rest = prefix.trim_start();
            continue;
        }
        if trimmed == "-v" {
            verbose = true;
            rest = "";
            continue;
        }
        if let Some(prefix) = trimmed.strip_suffix(" -v") {
            verbose = true;
            rest = prefix.trim_end();
            continue;
        }
        if let Some(prefix) = trimmed.strip_prefix("-i ").or_else(|| trimmed.strip_prefix("--ids ")) {
            ids = true;
            rest = prefix.trim_start();
            continue;
        }
        if trimmed == "-i" || trimmed == "--ids" {
            ids = true;
            rest = "";
            continue;
        }
        if let Some(prefix) = trimmed
            .strip_suffix(" -i")
            .or_else(|| trimmed.strip_suffix(" --ids"))
        {
            ids = true;
            rest = prefix.trim_end();
            continue;
        }
        if let Some((head, last)) = split_last(trimmed) {
            if let Ok(limit) = last.parse::<usize>() {
                if let Some((head2, flag)) = split_last(head) {
                    if flag == "-n" || flag == "--max-tokens" {
                        max_tokens = Some(limit);
                        rest = head2;
                        continue;
                    }
                }
            }
        }
        break;
    }
    ChatArgs {
        model: String::from(rest.trim()),
        verbose,
        max_tokens,
        ids,
        log,
    }
}

fn model_path(lang: Lang) -> String {
    let mut buffer = [0u8; ARG_LINE];
    let count = args(&mut buffer);
    if count < 0 {
        fail(lang, text_for(count, lang));
    }
    if count > 0 {
        return String::from(trim(&buffer[..count as usize]));
    }
    print!("{}", text(Msg::ChatModelPrompt, lang));
    let ReadResult::Line(count) = read_line(&mut buffer[..LINE]) else {
        fail(lang, text(Msg::ChatNoModel, lang))
    };
    String::from(trim(&buffer[..count]))
}

fn fail(lang: Lang, message: &str) -> ! {
    let _ = set_busy(false);
    let _ = set_prompt("", "");
    set_style(Style::Error as u8);
    println!("{}: {}", text(Msg::ChatLoadFailed, lang), message);
    exit(1)
}

fn write_all(fd: u64, mut bytes: &[u8]) -> bool {
    while !bytes.is_empty() {
        let written = write(fd, bytes);
        if written <= 0 {
            return false;
        }
        bytes = &bytes[written as usize..];
    }
    true
}

fn fail_log(lang: Lang, path: &str, code: i64) -> ! {
    let _ = set_busy(false);
    let _ = set_prompt("", "");
    set_style(Style::Error as u8);
    println!("{}: {} ({})", text(Msg::ChatLogFailed, lang), path, code);
    exit(1)
}

const LOAD_SLACK: u64 = 16 * 1024 * 1024;
const PAGE_TABLE_BYTES_PER_MIB: u64 = 2 * 1024;

fn load_footprint(size: u64) -> u64 {
    let tables = (size / (1024 * 1024)).saturating_mul(PAGE_TABLE_BYTES_PER_MIB);
    size.saturating_add(tables).saturating_add(LOAD_SLACK)
}

fn kv_per_token(config: &Config) -> u64 {
    let values = 2 * config.layers * config.kv_dim();
    (values * core::mem::size_of::<f32>()) as u64
}

fn capacity_for(config: &Config, available: u64) -> Option<usize> {
    let usable = available.saturating_sub(KV_RESERVE);
    let tokens = (usable / kv_per_token(config).max(1)) as usize;
    if tokens < CAPACITY_MIN {
        None
    } else {
        Some(tokens.min(CAPACITY_LIMIT))
    }
}

fn memory_line(lang: Lang, needed: u64, available: u64) -> String {
    let mut needed_buf = [0u8; 24];
    let mut free_buf = [0u8; 24];
    let needed = format_size_into(needed, &mut needed_buf);
    let free = format_size_into(available, &mut free_buf);
    format!(
        "{} {needed}, {} {free}",
        text(Msg::ChatNeedsMemory, lang),
        text(Msg::ChatAvailableMemory, lang)
    )
}

fn resolve_model(requested: &str) -> Result<(String, u64), i64> {
    match MappedFile::size(requested) {
        Ok(size) => Ok((String::from(requested), size)),
        Err(code) if code == -(ENOENT as i64) && !has_extension(requested) => {
            let alternative = format!("{requested}.gguf");
            let size = MappedFile::size(&alternative)?;
            Ok((alternative, size))
        }
        Err(code) => Err(code),
    }
}

fn fail_too_big(lang: Lang, path: &str, needed: u64, available: u64) -> ! {
    fail(
        lang,
        &format!("{path}: {}", memory_line(lang, needed, available)),
    )
}

fn chatml(user: &str) -> String {
    format!("<|im_start|>user\n{user}<|im_end|>\n<|im_start|>assistant\n")
}

fn stop_ids(tokenizer: &Tokenizer) -> Vec<u32> {
    let mut ids = Vec::new();
    for marker in ["<|im_end|>", "<|im_start|>", "<|endoftext|>"] {
        if let Some(id) = tokenizer.token_id(marker) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

fn remember(recent: &mut Vec<u32>, tokens: &[u32]) {
    if REPEAT_LAST_N == 0 {
        return;
    }
    recent.extend_from_slice(tokens);
    if recent.len() > REPEAT_LAST_N {
        let excess = recent.len() - REPEAT_LAST_N;
        recent.drain(..excess);
    }
}

fn context_label(context: u64) -> String {
    if context >= 1024 && context % 1024 == 0 {
        format!("{}K", context / 1024)
    } else {
        format!("{context}")
    }
}

struct Stream {
    width: usize,
    column: usize,
    indent: usize,
}

impl Stream {
    fn new() -> Self {
        let columns = term_columns() as usize;
        Self {
            width: columns.max(AI_INDENT + 16),
            column: 0,
            indent: 0,
        }
    }

    fn start(&mut self, column: usize, indent: usize) {
        self.column = column;
        self.indent = indent;
    }

    fn push(&mut self, text: &str) {
        let mut out = String::new();
        let mut line_start = false;
        for ch in text.chars() {
            if ch == '\n' {
                out.push('\n');
                line_start = true;
                self.column = 0;
                continue;
            }
            if line_start {
                for _ in 0..self.indent {
                    out.push(' ');
                }
                self.column = self.indent;
                line_start = false;
            }
            if self.column >= self.width {
                out.push('\n');
                for _ in 0..self.indent {
                    out.push(' ');
                }
                self.column = self.indent;
                if ch == ' ' {
                    continue;
                }
            }
            out.push(ch);
            self.column += 1;
        }
        if !out.is_empty() {
            write(1, out.as_bytes());
        }
    }
}

fn indent_text(length: usize) -> String {
    let mut text = String::new();
    for _ in 0..length {
        text.push(' ');
    }
    text
}

fn observe_cancel() -> u64 {
    let code = cancel();
    if code != 0 {
        CANCEL_CODE.store(code, Ordering::Release);
    }
    code
}

fn take_cancel_code() -> u64 {
    CANCEL_CODE.swap(0, Ordering::AcqRel)
}

fn aborted() -> bool {
    observe_cancel() != 0
}

fn print_speed(tokens: usize, prefill_ms: u64, generated: usize, elapsed: u64, lang: Lang) {
    set_style(Style::Hint as u8);
    if prefill_ms > 0 {
        println!(
            "{}{} {} {}, {}.{:02} {}",
            indent_text(AI_INDENT),
            text(Msg::ChatPrefill, lang),
            tokens,
            text(Msg::ChatTokens, lang),
            prefill_ms / 1000,
            (prefill_ms % 1000) / 10,
            text(Msg::ChatSeconds, lang)
        );
    }
    if generated == 0 || elapsed == 0 {
        return;
    }
    println!(
        "{}{} {} {}, {}.{:02} {}",
        indent_text(AI_INDENT),
        text(Msg::ChatGenerated, lang),
        generated,
        text(Msg::ChatTokens, lang),
        elapsed / 1000,
        (elapsed % 1000) / 10,
        text(Msg::ChatSeconds, lang)
    );
    let tenths = generated as u64 * 10_000 / elapsed;
    println!(
        "{}{} {}.{} {}",
        indent_text(AI_INDENT),
        text(Msg::ChatSpeed, lang),
        tenths / 10,
        tenths % 10,
        text(Msg::ChatTokPerSec, lang)
    );
}

fn print_context(used: usize, capacity: usize, lang: Lang) {
    set_style(Style::Hint as u8);
    println!(
        "{}{} {} / {} {}",
        indent_text(AI_INDENT),
        text(Msg::ChatContextUsed, lang),
        used,
        capacity,
        text(Msg::ChatTokens, lang)
    );
}

#[no_mangle]
pub extern "C" fn _start() -> ! {
    let lang = current_lang();
    let _ = set_prompt(text(Msg::ChatEnter, lang), text(Msg::ChatExit, lang));
    let raw = model_path(lang);
    let ChatArgs {
        model,
        verbose,
        max_tokens,
        ids: show_ids,
        log: log_path,
    } = parse_args(&raw);
    let requested = model.as_str();
    if requested.is_empty() {
        set_style(Style::Error as u8);
        println!("{}", text(Msg::ChatNoModel, lang));
        exit(1)
    }
    let (path, size) = match resolve_model(requested) {
        Ok(opened) => opened,
        Err(code) => fail(
            lang,
            &format!("{}: {} ({})", requested, text_for(code, lang), code),
        ),
    };
    let log_fd = match log_path.as_deref() {
        Some(log_path) => {
            let fd = open(log_path, O_WRONLY | O_CREAT | O_TRUNC);
            if fd < 0 {
                fail_log(lang, log_path, fd);
            }
            let limit = match max_tokens {
                Some(limit) => format!("{limit}"),
                None => String::from("unlimited"),
            };
            let header = format!(
                "MINDOS CHAT LOG\nmodel: {path}\nmax_tokens: {limit}\nids: {}\n",
                if show_ids { "yes" } else { "no" }
            );
            if !write_all(fd as u64, header.as_bytes()) {
                let _ = close(fd as u64);
                fail_log(lang, log_path, -1);
            }
            Some(fd as u64)
        }
        None => None,
    };
    let available = available_bytes();
    let needed = load_footprint(size);
    if needed > available {
        fail_too_big(lang, &path, needed, available);
    }
    let _ = progress_wait(progress_kind::LOAD);
    let config = match check_model(&path) {
        Ok(config) => config,
        Err(MetadataError::File(code)) => {
            let _ = progress(0, 0, progress_kind::LOAD);
            fail(
                lang,
                &format!("{}: {} ({})", requested, text_for(code, lang), code),
            )
        }
        Err(error) => {
            let _ = progress(0, 0, progress_kind::LOAD);
            fail(lang, &format!("{error}"))
        }
    };
    let mapping = match MappedFile::open(&path) {
        Ok(mapping) => mapping,
        Err(CANCELLED) => {
            set_style(Style::Hint as u8);
            println!("{}", text(Msg::ChatCancelled, lang));
            exit(0)
        }
        Err(code) => {
            let _ = progress(0, 0, progress_kind::LOAD);
            fail(
                lang,
                &format!("{path}: {} ({})", text_for(code, lang), code),
            )
        }
    };
    let _ = progress_wait(progress_kind::LOAD);
    let gguf = match Gguf::open(mapping.as_bytes()) {
        Ok(gguf) => gguf,
        Err(error) => {
            let _ = progress(0, 0, progress_kind::LOAD);
            fail(lang, &format!("{error}"))
        }
    };
    let tokenizer = match Tokenizer::from_gguf(&gguf) {
        Ok(tokenizer) => tokenizer,
        Err(error) => {
            let _ = progress(0, 0, progress_kind::LOAD);
            fail(lang, &format!("{error}"))
        }
    };
    let available = available_bytes();
    let capacity = match capacity_for(&config, available) {
        Some(capacity) => capacity,
        None => {
            let _ = progress(0, 0, progress_kind::LOAD);
            fail(
                lang,
                &format!(
                    "{path}: {}",
                    memory_line(
                        lang,
                        kv_per_token(&config).saturating_mul(CAPACITY_MIN as u64) + KV_RESERVE,
                        available
                    )
                ),
            )
        }
    };
    let mut model = match Model::from_mapped_gguf(&gguf, capacity) {
        Ok(model) => model,
        Err(error) => {
            let _ = progress(0, 0, progress_kind::LOAD);
            fail(lang, &format!("{error}"))
        }
    };
    let _ = progress(0, 0, progress_kind::LOAD);
    model.set_abort_hook(Some(aborted));
    let mut logits = vec![0f32; model.config().vocab];
    let mut sampler = match Sampler::new(0.0, None, 42)
        .and_then(|sampler| sampler.with_repeat_penalty(REPEAT_PENALTY, REPEAT_LAST_N))
    {
        Ok(sampler) => sampler,
        Err(error) => fail(lang, &format!("{error}")),
    };
    let stops = stop_ids(&tokenizer);
    set_level(Level::Avx2);
    set_int8_kinds(&[
        TensorType::Q4_0,
        TensorType::Q5_0,
        TensorType::Q8_0,
        TensorType::Q4K,
        TensorType::Q6K,
    ]);
    let architecture = gguf.find_str("general.architecture").unwrap_or("?");
    let context = gguf.find_u64(&format!("{architecture}.context_length"));
    set_style(Style::Success as u8);
    println!(
        "{}{}{}",
        text(Msg::ChatLoadedPrefix, lang),
        architecture,
        text(Msg::ChatLoadedSuffix, lang)
    );
    if let Some(context) = context {
        set_style(Style::Hint as u8);
        println!(
            "{} {} {}",
            text(Msg::ChatContext, lang),
            context_label(context),
            text(Msg::ChatTokens, lang)
        );
        if capacity < context as usize {
            println!(
                "{} {} {}",
                text(Msg::ChatContextLimited, lang),
                capacity,
                text(Msg::ChatTokens, lang)
            );
        }
    }
    if verbose {
        let mut model_buf = [0u8; 32];
        let mut free_buf = [0u8; 32];
        let model_size = format_size_into(mapping.as_bytes().len() as u64, &mut model_buf);
        let free = format_size_into(available_bytes(), &mut free_buf);
        set_style(Style::Hint as u8);
        println!(
            "{}{} {} {}, {} {}",
            indent_text(AI_INDENT),
            text(Msg::ChatMemory, lang),
            text(Msg::ChatModel, lang),
            model_size,
            text(Msg::ChatFree, lang),
            free
        );
    }
    println!();

    let mut stream = Stream::new();
    let mut buffer = [0u8; LINE];
    let mut recent: Vec<u32> = Vec::new();
    let mut bye = false;
    loop {
        let count = match read_line(&mut buffer) {
            ReadResult::Line(count) => count,
            ReadResult::Exit => {
                bye = true;
                break;
            }
            ReadResult::Closed => break,
        };
        let prompt = trim(&buffer[..count]);
        if prompt.is_empty() || prompt.eq_ignore_ascii_case("exit") {
            break;
        }
        if prompt.eq_ignore_ascii_case("reset") {
            model.reset();
            recent.clear();
            let _ = clear_screen();
            set_style(Style::Hint as u8);
            println!("{}", text(Msg::ChatReset, lang));
            continue;
        }
        let mut turn = String::new();
        if model.position() > 0 {
            turn.push_str("<|im_end|>\n");
        }
        turn.push_str(&chatml(prompt));
        let tokens = tokenizer.encode_to_vec(&turn);
        if tokens.is_empty() || tokens.len() + MIN_REPLY > capacity {
            set_style(Style::Error as u8);
            println!("{}", text(Msg::ChatTooLong, lang));
            continue;
        }
        if model.position() + tokens.len() + MIN_REPLY > capacity {
            set_style(Style::Error as u8);
            println!("{}", text(Msg::ChatContextFull, lang));
            continue;
        }
        set_style(Style::Text as u8);
        print!("\n{} ", text(Msg::ChatYou, lang));
        stream.start(text(Msg::ChatYou, lang).chars().count() + 1, 0);
        stream.push(prompt);
        print!("\n");
        let busy = Busy::new();
        let _ = progress(0, 1, progress_kind::THINK);
        yield_now();
        CANCEL_CODE.store(0, Ordering::Release);
        let mut cancelled = false;
        let prefill_started = uptime_ms();
        if let Err(error) = model.forward_batch(&tokens) {
            if error == ModelError::Cancelled {
                cancelled = true;
                model.reset();
                recent.clear();
            } else {
                fail(lang, &format!("{error}"));
            }
        }
        let prefill_ms = uptime_ms().saturating_sub(prefill_started);
        if !cancelled {
            remember(&mut recent, &tokens);
            if let Err(error) = model.logits(&mut logits) {
                fail(lang, &format!("{error}"));
            }
        }
        let code = if cancelled {
            take_cancel_code()
        } else {
            observe_cancel()
        };
        if code == 2 {
            bye = true;
        }
        let _ = progress(0, 0, progress_kind::THINK);
        if cancelled || code != 0 {
            drop(busy);
            if bye {
                break;
            }
            set_style(Style::Hint as u8);
            println!();
            continue;
        }
        set_style(Style::Title as u8);
        print!("{}{} ", indent_text(AI_INDENT), text(Msg::ChatAi, lang));
        stream.start(
            AI_INDENT + text(Msg::ChatAi, lang).chars().count() + 1,
            AI_INDENT,
        );
        yield_now();
        let started = uptime_ms();
        let mut decoder = tokenizer.stream();
        let mut generated = 0usize;
        let mut generated_ids: Vec<u32> = Vec::new();
        let mut reply = String::new();
        let mut stopped = false;
        CANCEL_CODE.store(0, Ordering::Release);
        let limit = max_tokens.unwrap_or(usize::MAX);
        while model.position() < capacity && generated < limit {
            let code = observe_cancel();
            if code == 1 {
                stopped = true;
                break;
            }
            if code == 2 {
                bye = true;
                stopped = true;
                break;
            }
            let next = match sampler.pick_with_history(&mut logits, &recent) {
                Ok(next) => next,
                Err(error) => fail(lang, &format!("{error}")),
            };
            if stops.contains(&next) {
                break;
            }
            remember(&mut recent, &[next]);
            generated_ids.push(next);
            let piece = decoder.push(next);
            if !piece.is_empty() {
                reply.push_str(&piece);
                stream.push(&piece);
            }
            generated += 1;
            yield_now();
            if let Err(error) = model.forward(next) {
                if error == ModelError::Cancelled {
                    if take_cancel_code() == 2 {
                        bye = true;
                    }
                    stopped = true;
                    break;
                }
                fail(lang, &format!("{error}"));
            }
            if let Err(error) = model.logits(&mut logits) {
                fail(lang, &format!("{error}"));
            }
        }
        let tail = decoder.finish();
        if !tail.is_empty() {
            reply.push_str(&tail);
            stream.push(&tail);
        }
        let elapsed = uptime_ms().saturating_sub(started);
        println!();
        drop(busy);
        if verbose {
            print_speed(tokens.len(), prefill_ms, generated, elapsed, lang);
            print_context(model.position(), capacity, lang);
        }
        if show_ids {
            set_style(Style::Hint as u8);
            print!("ids        :");
            for id in &generated_ids {
                print!(" {id}");
            }
            println!();
        }
        if let Some(fd) = log_fd {
            let block = format_turn(&TurnLog {
                prompt,
                response: &reply,
                prefill_tokens: tokens.len(),
                prefill_ms,
                generated,
                elapsed_ms: elapsed,
                context_used: model.position(),
                context_capacity: capacity,
                ids: &generated_ids,
                show_ids,
            });
            if !write_all(fd, block.as_bytes()) {
                let _ = close(fd);
                fail_log(lang, log_path.as_deref().unwrap_or("?"), -1);
            }
        }
        if bye {
            break;
        }
        if stopped {
            continue;
        }
    }
    if bye {
        set_style(Style::Hint as u8);
        println!();
        println!("{}", text(Msg::ChatBye, lang));
    }
    if let Some(fd) = log_fd {
        let _ = close(fd);
    }
    let _ = set_busy(false);
    let _ = set_prompt("", "");
    exit(0)
}
