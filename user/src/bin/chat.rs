#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

use mindlm_core::chat::ChatFormat;
use mindlm_core::gguf::{Gguf, TensorType};
use mindlm_core::model::{
    maximum_capacity, resolve_capacity, CapacityError, Model, ModelError,
};
use mindlm_core::quant::{set_int8_kinds, set_level, Level};
use mindlm_core::sampler::Sampler;
use mindlm_core::sampling::SamplingProfile;
use mindlm_core::tokenizer::Tokenizer;
use mindos_common::chat_log::{
    extract_log_option, format_header, format_turn, SamplingHeader, TurnLog,
};
use mindos_common::display::fallback as display_fallback;
use mindos_common::errno::{text_for, ENOENT};
use mindos_common::format::format_size_into;
use mindos_common::i18n::{text, Lang, Msg};
use mindos_common::progress as progress_kind;
use mindos_common::style::Style;
use mindos_common::version;
use mindos_user::mapping::{MappedFile, CANCELLED};
use mindos_user::model_meta::{check_model, MetadataError};
use mindos_user::versions;
use mindos_user::{
    args, available_bytes, cancel, clear_screen, close, exit, heap_remaining_bytes,
    lang as kernel_lang, open, print, println, progress, progress_wait, read, set_busy, set_prompt,
    set_style, term_columns, uptime_ms, write, yield_now, Busy, LANG_UK, O_CREAT, O_TRUNC,
    O_WRONLY,
};

const KV_RESERVE: u64 = 32 * 1024 * 1024;
const LINE: usize = 256;
const ARG_LINE: usize = 1024;
const AI_INDENT: usize = 4;
const MIN_REPLY: usize = 16;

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

struct ChatArgs {
    model: String,
    verbose: bool,
    max_tokens: Option<usize>,
    ctx: Option<usize>,
    thinking: bool,
    ids: bool,
    log: Option<String>,
    temperature: Option<f32>,
    top_p: Option<f32>,
    top_k: Option<usize>,
    seed: Option<u64>,
    repeat_penalty: Option<f32>,
    repeat_last_n: Option<usize>,
    bench: bool,
}

enum ArgError {
    BadOption { flag: &'static str, value: Option<String> },
    BenchConflict,
}

struct EffectiveSampling {
    profile: SamplingProfile,
    label: &'static str,
}

fn parse_f32_option(flag: &'static str, value: &str) -> Result<f32, ArgError> {
    let parsed = value.parse::<f32>().map_err(|_| ArgError::BadOption {
        flag,
        value: Some(String::from(value)),
    })?;
    if !parsed.is_finite() {
        return Err(ArgError::BadOption {
            flag,
            value: Some(String::from(value)),
        });
    }
    Ok(parsed)
}

fn parse_usize_option(flag: &'static str, value: &str) -> Result<usize, ArgError> {
    value.parse::<usize>().map_err(|_| ArgError::BadOption {
        flag,
        value: Some(String::from(value)),
    })
}

fn parse_u64_option(flag: &'static str, value: &str) -> Result<u64, ArgError> {
    value.parse::<u64>().map_err(|_| ArgError::BadOption {
        flag,
        value: Some(String::from(value)),
    })
}

fn next_option<'a>(
    tokens: &[&'a str],
    index: &mut usize,
    flag: &'static str,
) -> Result<&'a str, ArgError> {
    *index += 1;
    tokens.get(*index).copied().ok_or(ArgError::BadOption {
        flag,
        value: None,
    })
}

fn parse_args(raw: &str) -> Result<ChatArgs, ArgError> {
    let (without_log, log) = extract_log_option(raw);
    let tokens: Vec<&str> = without_log.split_whitespace().collect();
    let mut model = String::new();
    let mut verbose = false;
    let mut max_tokens = None;
    let mut ctx = None;
    let mut thinking = false;
    let mut ids = false;
    let mut temperature = None;
    let mut top_p = None;
    let mut top_k = None;
    let mut seed = None;
    let mut repeat_penalty = None;
    let mut repeat_last_n = None;
    let mut bench = false;
    let mut index = 0usize;
    while index < tokens.len() {
        let token = tokens[index];
        match token {
            "-v" => verbose = true,
            "--think" => thinking = true,
            "-i" | "--ids" => ids = true,
            "--bench" => bench = true,
            "-n" | "--max-tokens" => {
                let value = next_option(&tokens, &mut index, "--max-tokens")?;
                max_tokens = Some(parse_usize_option("--max-tokens", value)?);
            }
            "-c" | "--ctx" => {
                let value = next_option(&tokens, &mut index, "--ctx")?;
                ctx = Some(parse_usize_option("--ctx", value)?);
            }
            "--temp" => {
                let value = next_option(&tokens, &mut index, "--temp")?;
                let parsed = parse_f32_option("--temp", value)?;
                if parsed < 0.0 {
                    return Err(ArgError::BadOption {
                        flag: "--temp",
                        value: Some(String::from(value)),
                    });
                }
                temperature = Some(parsed);
            }
            "--top-p" => {
                let value = next_option(&tokens, &mut index, "--top-p")?;
                let parsed = parse_f32_option("--top-p", value)?;
                if !(parsed > 0.0 && parsed <= 1.0) {
                    return Err(ArgError::BadOption {
                        flag: "--top-p",
                        value: Some(String::from(value)),
                    });
                }
                top_p = Some(parsed);
            }
            "--top-k" => {
                let value = next_option(&tokens, &mut index, "--top-k")?;
                let parsed = parse_usize_option("--top-k", value)?;
                if parsed == 0 {
                    return Err(ArgError::BadOption {
                        flag: "--top-k",
                        value: Some(String::from(value)),
                    });
                }
                top_k = Some(parsed);
            }
            "--seed" => {
                let value = next_option(&tokens, &mut index, "--seed")?;
                seed = Some(parse_u64_option("--seed", value)?);
            }
            "--repeat-penalty" => {
                let value = next_option(&tokens, &mut index, "--repeat-penalty")?;
                let parsed = parse_f32_option("--repeat-penalty", value)?;
                if parsed <= 0.0 {
                    return Err(ArgError::BadOption {
                        flag: "--repeat-penalty",
                        value: Some(String::from(value)),
                    });
                }
                repeat_penalty = Some(parsed);
            }
            "--repeat-last-n" => {
                let value = next_option(&tokens, &mut index, "--repeat-last-n")?;
                repeat_last_n = Some(parse_usize_option("--repeat-last-n", value)?);
            }
            _ => {
                if !model.is_empty() {
                    model.push(' ');
                }
                model.push_str(token);
            }
        }
        index += 1;
    }
    if bench
        && (temperature.is_some()
            || top_p.is_some()
            || top_k.is_some()
            || seed.is_some()
            || repeat_penalty.is_some()
            || repeat_last_n.is_some())
    {
        return Err(ArgError::BenchConflict);
    }
    Ok(ChatArgs {
        model,
        verbose,
        max_tokens,
        ctx,
        thinking,
        ids,
        log,
        temperature,
        top_p,
        top_k,
        seed,
        repeat_penalty,
        repeat_last_n,
        bench,
    })
}

fn report_arg_error(lang: Lang, error: ArgError) -> ! {
    set_style(Style::Error as u8);
    match error {
        ArgError::BenchConflict => println!("{}", text(Msg::ChatBenchConflict, lang)),
        ArgError::BadOption { flag, value } => match value {
            Some(value) => println!("{}: {flag} {value}", text(Msg::ChatBadOption, lang)),
            None => println!("{}: {flag}", text(Msg::ChatBadOption, lang)),
        },
    }
    println!("{}", text(Msg::UsageChat, lang));
    exit(1)
}

fn effective_sampling(
    format: ChatFormat,
    thinking: bool,
    size_label: Option<&str>,
    temperature: Option<f32>,
    top_p: Option<f32>,
    top_k: Option<usize>,
    seed: Option<u64>,
    repeat_penalty: Option<f32>,
    repeat_last_n: Option<usize>,
    bench: bool,
) -> EffectiveSampling {
    if bench {
        return EffectiveSampling {
            profile: SamplingProfile::bench(),
            label: "bench",
        };
    }
    let mut profile = format.sampling_profile(thinking, size_label);
    let mut custom = false;
    if let Some(value) = temperature {
        profile.temperature = value;
        custom = true;
    }
    if let Some(value) = top_p {
        profile.top_p = value;
        custom = true;
    }
    if let Some(value) = top_k {
        profile.top_k = Some(value);
        custom = true;
    }
    if let Some(value) = seed {
        profile.seed = value;
        custom = true;
    }
    if let Some(value) = repeat_penalty {
        profile.repeat_penalty = value;
        custom = true;
    }
    if let Some(value) = repeat_last_n {
        profile.repeat_last_n = value;
        custom = true;
    }
    EffectiveSampling {
        profile,
        label: if custom {
            "custom"
        } else {
            format.sampling_name()
        },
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

fn remember(recent: &mut Vec<u32>, tokens: &[u32], keep: usize) {
    if keep == 0 {
        return;
    }
    recent.extend_from_slice(tokens);
    if recent.len() > keep {
        let excess = recent.len() - keep;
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

    fn push_glyph(&mut self, out: &mut String, line_start: &mut bool, ch: char) {
        if ch == '\n' {
            out.push('\n');
            *line_start = true;
            self.column = 0;
            return;
        }
        if *line_start {
            for _ in 0..self.indent {
                out.push(' ');
            }
            self.column = self.indent;
            *line_start = false;
        }
        if self.column >= self.width {
            out.push('\n');
            for _ in 0..self.indent {
                out.push(' ');
            }
            self.column = self.indent;
            if ch == ' ' {
                return;
            }
        }
        out.push(ch);
        self.column += 1;
    }

    fn push(&mut self, text: &str) {
        let mut out = String::new();
        let mut line_start = false;
        for ch in text.chars() {
            if let Some(replacement) = display_fallback(ch) {
                for mapped in replacement.chars() {
                    self.push_glyph(&mut out, &mut line_start, mapped);
                }
            } else {
                self.push_glyph(&mut out, &mut line_start, ch);
            }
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
    let args = match parse_args(&raw) {
        Ok(args) => args,
        Err(error) => report_arg_error(lang, error),
    };
    let ChatArgs {
        model,
        verbose,
        max_tokens,
        ctx,
        thinking,
        ids: show_ids,
        log: log_path,
        temperature,
        top_p,
        top_k,
        seed,
        repeat_penalty,
        repeat_last_n,
        bench,
    } = args;
    let requested = model.as_str();
    if requested == "--version" || requested == "-V" {
        println!("{}", version::label("chat", versions::CHAT));
        exit(0)
    }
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
    let format = match ChatFormat::from_gguf(&gguf) {
        Ok(format) => format,
        Err(error) => {
            let _ = progress(0, 0, progress_kind::LOAD);
            fail(lang, &format!("{error}"))
        }
    };
    let stops = match format.stop_ids(&tokenizer) {
        Ok(stops) => stops,
        Err(error) => {
            let _ = progress(0, 0, progress_kind::LOAD);
            fail(lang, &format!("{error}"))
        }
    };
    let sampling = effective_sampling(
        format,
        thinking,
        gguf.find_str("general.size_label"),
        temperature,
        top_p,
        top_k,
        seed,
        repeat_penalty,
        repeat_last_n,
        bench,
    );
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
            let sampling_header = SamplingHeader {
                temperature: sampling.profile.temperature,
                top_p: sampling.profile.top_p,
                top_k: sampling.profile.top_k,
                seed: sampling.profile.seed,
                repeat_penalty: sampling.profile.repeat_penalty,
                repeat_last_n: sampling.profile.repeat_last_n,
                profile: sampling.label,
            };
            let header = format_header(
                "chat",
                versions::CHAT,
                version::BUILD_STAMP,
                &path,
                &limit,
                show_ids,
                &sampling_header,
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
    let heap_available = heap_remaining_bytes();
    let budget = available
        .min(heap_available)
        .saturating_sub(KV_RESERVE);
    let capacity = match resolve_capacity(&config, ctx, budget) {
        Ok(capacity) => capacity,
        Err(CapacityError::Invalid) => {
            let _ = progress(0, 0, progress_kind::LOAD);
            fail(lang, text(Msg::ChatContextInvalid, lang))
        }
        Err(CapacityError::TooLarge { max }) => {
            let _ = progress(0, 0, progress_kind::LOAD);
            fail(
                lang,
                &format!(
                    "{} {} {}",
                    text(Msg::ChatContextMax, lang),
                    max,
                    text(Msg::ChatTokens, lang)
                ),
            )
        }
        Err(CapacityError::NoMemory {
            needed,
            available,
        }) => {
            let _ = progress(0, 0, progress_kind::LOAD);
            fail(
                lang,
                &format!("{path}: {}", memory_line(lang, needed, available)),
            )
        }
        Err(CapacityError::Overflow) => {
            let _ = progress(0, 0, progress_kind::LOAD);
            fail(lang, text(Msg::ChatContextOverflow, lang))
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
    let mut logits = match model.logits_buffer() {
        Ok(logits) => logits,
        Err(error) => {
            let _ = progress(0, 0, progress_kind::LOAD);
            fail(lang, &format!("{error}"))
        }
    };
    let mut sampler = match sampling.profile.sampler().and_then(|sampler| {
        sampler.with_repeat_penalty(
            sampling.profile.repeat_penalty,
            sampling.profile.repeat_last_n,
        )
    }) {
        Ok(sampler) => sampler,
        Err(error) => fail(lang, &format!("{error}")),
    };
    set_level(Level::Avx2);
    set_int8_kinds(&[
        TensorType::Q4_0,
        TensorType::Q5_0,
        TensorType::Q8_0,
        TensorType::Q4K,
        TensorType::Q5K,
        TensorType::Q6K,
    ]);
    let architecture = gguf.find_str("general.architecture").unwrap_or("?");
    let context = config.context_length;
    set_style(Style::Success as u8);
    println!(
        "{}{}{}",
        text(Msg::ChatLoadedPrefix, lang),
        architecture,
        text(Msg::ChatLoadedSuffix, lang)
    );
    if let Some(context) = context {
        set_style(Style::Hint as u8);
        if capacity < context {
            println!(
                "{} {} / {} {}",
                text(Msg::ChatContextLimited, lang),
                capacity,
                context,
                text(Msg::ChatTokens, lang)
            );
            if let Ok(maximum) = maximum_capacity(&config, budget) {
                if maximum > capacity {
                    println!(
                        "{} chat {} -c {}",
                        text(Msg::ChatContextMore, lang),
                        requested,
                        maximum
                    );
                }
            }
        } else {
            println!(
                "{} {} {}",
                text(Msg::ChatContext, lang),
                context_label(context as u64),
                text(Msg::ChatTokens, lang)
            );
        }
    }
    match format.thinking_mode() {
        mindlm_core::chat::ThinkingMode::Optional => {
            set_style(Style::Hint as u8);
            if thinking {
                println!("{}", text(Msg::ChatThinkingOn, lang));
            } else {
                println!("{}", text(Msg::ChatThinkingOff, lang));
                println!(
                    "{} chat {} --think",
                    text(Msg::ChatThinkingEnable, lang),
                    requested
                );
            }
        }
        mindlm_core::chat::ThinkingMode::Always => {
            set_style(Style::Hint as u8);
            println!("{}", text(Msg::ChatThinkingAlways, lang));
            println!("{}", text(Msg::ChatThinkingFixed, lang));
        }
        mindlm_core::chat::ThinkingMode::None => {
            set_style(Style::Hint as u8);
            println!("{}", text(Msg::ChatThinkingNotSupported, lang));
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
            turn.push_str(format.turn_end());
            turn.push_str(&format.continuation_with(prompt, thinking));
        } else {
            turn.push_str(&format.prompt_with(None, prompt, thinking));
        }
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
            remember(&mut recent, &tokens, sampling.profile.repeat_last_n);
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
            remember(&mut recent, &[next], sampling.profile.repeat_last_n);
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
