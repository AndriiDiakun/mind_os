use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

use mindlm_core::gguf::Gguf;
use mindlm_core::model::Model;
use mindlm_core::source::TensorSource;
use mindlm_core::tokenizer::Tokenizer;

use crate::chatml::ChatFormat;
use crate::load;

pub struct Options {
    pub top: usize,
    pub chat: bool,
    pub json: bool,
    pub stdin: bool,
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
    match print_logits(&gguf, &tokenizer, options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(1)
        }
    }
}

fn print_logits<S: TensorSource>(
    gguf: &Gguf<S>,
    tokenizer: &Tokenizer,
    options: &Options,
) -> Result<(), String> {
    if options.top == 0 {
        return Err(String::from("--top must be at least 1"));
    }
    let text = if options.stdin {
        read_stdin()?
    } else {
        options.text.clone()
    };
    if text.trim().is_empty() {
        return Err(String::from(
            "give a prompt on the command line or pass --stdin",
        ));
    }
    let wrapped = if options.chat {
        ChatFormat::from_gguf(gguf)
            .map_err(|error| error.to_string())?
            .prompt(None, &text)
    } else {
        text
    };
    let tokens = tokenizer.encode_to_vec(&wrapped);
    if tokens.is_empty() {
        return Err(String::from("the prompt encodes to no tokens"));
    }

    let mut model = Model::load(gguf, tokens.len()).map_err(|error| error.to_string())?;
    model
        .forward_batch(&tokens)
        .map_err(|error| error.to_string())?;
    let mut logits = vec![0f32; model.config().vocab];
    model
        .logits(&mut logits)
        .map_err(|error| error.to_string())?;

    let mut ranked: Vec<(usize, f32)> = logits
        .iter()
        .enumerate()
        .map(|(index, &value)| (index, value))
        .collect();
    ranked.sort_unstable_by(|left, right| right.1.total_cmp(&left.1));
    let top = ranked.len().min(options.top);

    if options.json {
        print_json(tokenizer, &tokens, &ranked[..top]);
    } else {
        println!("prompt     : {} tokens", tokens.len());
        println!("position   : {}", model.position());
        println!("{:>8}  {:>13}  token", "id", "logit");
        for &(id, value) in &ranked[..top] {
            println!(
                "{:>8}  {:>13.6}  {}",
                id,
                value,
                escape(&tokenizer.decode(&[id as u32]))
            );
        }
    }
    Ok(())
}

fn print_json(tokenizer: &Tokenizer, tokens: &[u32], ranked: &[(usize, f32)]) {
    let mut out = String::from("{\"tokens\":[");
    for (index, token) in tokens.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&token.to_string());
    }
    out.push_str("],\"logits\":[");
    for (index, &(id, value)) in ranked.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"id\":{},\"logit\":{:.6},\"token\":\"{}\"}}",
            id,
            value,
            escape_json(&tokenizer.decode(&[id as u32]))
        ));
    }
    out.push_str("]}");
    println!("{out}");
}

fn read_stdin() -> Result<String, String> {
    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .map_err(|error| format!("cannot read stdin: {error}"))?;
    Ok(text)
}

fn escape(text: &str) -> String {
    let mut out = String::new();
    for symbol in text.chars() {
        match symbol {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

fn escape_json(text: &str) -> String {
    let mut out = String::new();
    for symbol in text.chars() {
        match symbol {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other if (other as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", other as u32)),
            other => out.push(other),
        }
    }
    out
}
