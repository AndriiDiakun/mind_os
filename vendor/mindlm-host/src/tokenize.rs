use std::fmt::Write as _;
use std::io::{Read, Write};
use std::path::Path;
use std::process::ExitCode;

use mindlm_core::tokenizer::Tokenizer;

use crate::load;

pub struct Options {
    pub json: bool,
    pub tokens: bool,
    pub stdin: bool,
    pub batch: bool,
    pub text: String,
}

pub fn run(path: &Path, options: &Options) -> ExitCode {
    let gguf = match load::open(path) {
        Ok(gguf) => gguf,
        Err(code) => return code,
    };
    let tokenizer = match Tokenizer::from_gguf(&gguf) {
        Ok(tokenizer) => tokenizer,
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            return ExitCode::from(1);
        }
    };

    let result = if options.batch {
        run_batch(&tokenizer, options)
    } else {
        run_single(&tokenizer, options)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(1)
        }
    }
}

fn run_single(tokenizer: &Tokenizer, options: &Options) -> Result<(), String> {
    let text = if options.stdin {
        read_stdin_string()?
    } else {
        options.text.clone()
    };
    let ids = tokenizer.encode_to_vec(&text);
    if options.json {
        println!("{}", json_line(tokenizer, &ids, options.tokens));
    } else {
        print_plain(tokenizer, &ids, options.tokens);
    }
    Ok(())
}

fn run_batch(tokenizer: &Tokenizer, options: &Options) -> Result<(), String> {
    let mut data = Vec::new();
    std::io::stdin()
        .read_to_end(&mut data)
        .map_err(|error| format!("cannot read stdin: {error}"))?;
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());

    let mut offset = 0usize;
    while offset < data.len() {
        let header = data
            .get(offset..offset + 4)
            .ok_or_else(|| String::from("truncated frame header"))?;
        let length = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
        offset += 4;
        let end = offset
            .checked_add(length)
            .ok_or_else(|| String::from("frame length overflows"))?;
        let frame = data
            .get(offset..end)
            .ok_or_else(|| String::from("truncated frame body"))?;
        let text =
            std::str::from_utf8(frame).map_err(|_| String::from("frame is not valid UTF-8"))?;
        let ids = tokenizer.encode_to_vec(text);
        writeln!(out, "{}", json_line(tokenizer, &ids, options.tokens))
            .map_err(|error| format!("cannot write output: {error}"))?;
        offset = end;
    }
    out.flush()
        .map_err(|error| format!("cannot flush output: {error}"))
}

fn read_stdin_string() -> Result<String, String> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read stdin: {error}"))?;
    String::from_utf8(bytes).map_err(|_| String::from("stdin is not valid UTF-8"))
}

fn print_plain(tokenizer: &Tokenizer, ids: &[u32], tokens: bool) {
    let line = ids.iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
    println!("{line}");
    if tokens {
        let decoded = ids
            .iter()
            .map(|&id| tokenizer.decode(&[id]))
            .collect::<Vec<_>>()
            .join(" | ");
        println!("tokens     : {decoded}");
    }
    println!("count      : {}", ids.len());
    println!("vocabulary : {}", tokenizer.token_count());
    println!("merges     : {}", tokenizer.merge_count());
    println!("specials   : {}", tokenizer.special_count());
    println!("unicode    : {}", mindlm_core::tokenizer::UNICODE_VERSION);
}

fn json_line(tokenizer: &Tokenizer, ids: &[u32], tokens: bool) -> String {
    let mut out = String::new();
    out.push_str("{\"ids\":[");
    for (index, id) in ids.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(out, "{id}");
    }
    out.push(']');
    if tokens {
        out.push_str(",\"tokens\":[");
        for (index, id) in ids.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push('"');
            escape_json(tokenizer.token(*id).unwrap_or(""), &mut out);
            out.push('"');
        }
        out.push(']');
    }
    out.push('}');
    out
}

fn escape_json(text: &str, out: &mut String) {
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if (control as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", control as u32);
            }
            other => out.push(other),
        }
    }
}
