mod chat;
mod chatml;
mod dequant;
mod dialog;
mod file_source;
mod format;
mod generate;
mod inspect;
mod load;
mod logits;
mod prompt;
mod scan;
mod stops;
mod tensor;
mod tokenize;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mindlm_core::gguf::TensorType;
use mindlm_core::quant::{set_int8_kinds, set_level, Level};

const MAX_MAX_TOKENS: usize = 1 << 20;

const USAGE: &str = "usage:
  mindlm-host inspect <model.gguf> [--tensors]
  mindlm-host scan <model.gguf>
  mindlm-host dequant <model.gguf> --all
  mindlm-host dequant <model.gguf> <tensor> [--raw <file>]
  mindlm-host tensor <model.gguf> <tensor> [--row N | --rows N]
  mindlm-host tokenize <model.gguf> [--json] [--tokens] [--stdin] [--batch] [text...]
  mindlm-host logits <model.gguf> [--top N] [--chat] [--json] [--stdin] [text...]
  mindlm-host chat <model.gguf> [--max-tokens N] [--temperature F] [--top-p F] [--top-k N]
                 [--repeat-penalty F] [--repeat-last-n N] [--seed N] [--system TEXT]
                 [--stop TOKEN] [--ctx N] [--dialog] [--raw] [--stdin]
                 [--prompt-file PATH] [--ids] [--think] [text...]";

fn main() -> ExitCode {
    if let Err(message) = select_backend().and_then(|()| select_int8()) {
        eprintln!("{message}");
        return ExitCode::from(2);
    }
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("inspect") => match args.next() {
            Some(path) => {
                let verbose = args.next().as_deref() == Some("--tensors");
                inspect::run(Path::new(&path), verbose)
            }
            None => missing_path(),
        },
        Some("scan") => match args.next() {
            Some(path) => scan::run(Path::new(&path)),
            None => missing_path(),
        },
        Some("dequant") => match args.next() {
            Some(path) => dequant::run(Path::new(&path), &dequant_options(args)),
            None => missing_path(),
        },
        Some("tensor") => match args.next() {
            Some(path) => tensor::run(Path::new(&path), &tensor_options(args)),
            None => missing_path(),
        },
        Some("tokenize") => match args.next() {
            Some(path) => tokenize::run(Path::new(&path), &tokenize_options(args)),
            None => missing_path(),
        },
        Some("logits") => match args.next() {
            Some(path) => match logits_options(args) {
                Ok(options) => logits::run(Path::new(&path), &options),
                Err(message) => usage_error(&message),
            },
            None => missing_path(),
        },
        Some("chat") => match args.next() {
            Some(path) => match chat_options(args) {
                Ok(options) => chat::run(Path::new(&path), &options),
                Err(message) => usage_error(&message),
            },
            None => missing_path(),
        },
        Some(other) => {
            eprintln!("unknown command {other}");
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        None => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn select_backend() -> Result<(), String> {
    let Ok(name) = std::env::var("MINDOS_LM_BACKEND") else {
        return Ok(());
    };
    let level = Level::from_name(name.trim())
        .ok_or_else(|| format!("unknown backend {name}; use scalar, sse4.1 or avx2"))?;
    set_level(level);
    Ok(())
}

fn select_int8() -> Result<(), String> {
    let supported = [
        TensorType::Q4_0,
        TensorType::Q5_0,
        TensorType::Q8_0,
        TensorType::Q4K,
        TensorType::Q5K,
        TensorType::Q6K,
    ];
    let Ok(text) = std::env::var("MINDOS_LM_INT8") else {
        return Ok(());
    };
    let mut kinds = Vec::new();
    for part in text.split(',') {
        match part.trim() {
            "" => {}
            "off" | "none" => kinds.clear(),
            "all" => kinds.extend_from_slice(&supported),
            "q4_0" => kinds.push(TensorType::Q4_0),
            "q5_0" => kinds.push(TensorType::Q5_0),
            "q8_0" => kinds.push(TensorType::Q8_0),
            "q4_k" => kinds.push(TensorType::Q4K),
            "q6_k" => kinds.push(TensorType::Q6K),
            other => {
                return Err(format!(
                    "unknown int8 kind {other}; use q4_0, q5_0, q8_0, q4_k, q6_k, all or off"
                ));
            }
        }
    }
    set_int8_kinds(&kinds);
    Ok(())
}

fn dequant_options<I: Iterator<Item = String>>(args: I) -> dequant::Options {
    let mut options = dequant::Options {
        all: false,
        tensor: None,
        raw: None,
    };
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--all" => options.all = true,
            "--raw" => options.raw = args.next().map(PathBuf::from),
            other => options.tensor = Some(other.to_string()),
        }
    }
    options
}

fn tensor_options<I: Iterator<Item = String>>(args: I) -> tensor::Options {
    let mut options = tensor::Options {
        name: String::new(),
        row: 0,
        rows: None,
    };
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--row" => {
                options.row = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0)
            }
            "--rows" => options.rows = args.next().and_then(|value| value.parse().ok()),
            other => options.name = other.to_string(),
        }
    }
    options
}

fn tokenize_options<I: Iterator<Item = String>>(args: I) -> tokenize::Options {
    let mut options = tokenize::Options {
        json: false,
        tokens: false,
        stdin: false,
        batch: false,
        text: String::new(),
    };
    let mut words: Vec<String> = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--json" => options.json = true,
            "--tokens" => options.tokens = true,
            "--stdin" => options.stdin = true,
            "--batch" => options.batch = true,
            other => words.push(other.to_string()),
        }
    }
    options.text = words.join(" ");
    options
}

fn logits_options<I: Iterator<Item = String>>(args: I) -> Result<logits::Options, String> {
    let mut options = logits::Options {
        top: 5,
        chat: false,
        json: false,
        stdin: false,
        text: String::new(),
    };
    let mut words: Vec<String> = Vec::new();
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--top" => {
                let value = next_value(&mut args, "--top")?;
                options.top = value
                    .parse()
                    .map_err(|_| format!("--top needs a number, got {value}"))?;
            }
            "--chat" | "--chatml" => options.chat = true,
            "--json" => options.json = true,
            "--stdin" => options.stdin = true,
            other => words.push(other.to_string()),
        }
    }
    options.text = words.join(" ");
    Ok(options)
}

fn chat_options<I: Iterator<Item = String>>(args: I) -> Result<chat::Options, String> {
    let mut options = chat::Options {
        max_tokens: 16,
        temperature: 0.0,
        top_p: None,
        top_k: None,
        seed: 42,
        repeat_penalty: 1.0,
        repeat_last_n: 64,
        ctx: None,
        system: None,
        prompt_file: None,
        stop: Vec::new(),
        raw: false,
        stdin: false,
        ids: false,
        dialog: false,
        think: false,
        text: String::new(),
    };
    let mut words: Vec<String> = Vec::new();
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--max-tokens" => {
                let value = next_value(&mut args, "--max-tokens")?;
                let parsed: usize = value
                    .parse()
                    .map_err(|_| format!("--max-tokens needs a number, got {value}"))?;
                if parsed > MAX_MAX_TOKENS {
                    return Err(format!("--max-tokens must be at most {MAX_MAX_TOKENS}"));
                }
                options.max_tokens = parsed;
            }
            "--temperature" => {
                let value = next_value(&mut args, "--temperature")?;
                options.temperature = value
                    .parse()
                    .map_err(|_| format!("--temperature needs a number, got {value}"))?;
            }
            "--top-p" => {
                let value = next_value(&mut args, "--top-p")?;
                options.top_p = Some(
                    value
                        .parse()
                        .map_err(|_| format!("--top-p needs a number, got {value}"))?,
                );
            }
            "--top-k" => {
                let value = next_value(&mut args, "--top-k")?;
                options.top_k = Some(
                    value
                        .parse()
                        .map_err(|_| format!("--top-k needs a number, got {value}"))?,
                );
            }
            "--seed" => {
                let value = next_value(&mut args, "--seed")?;
                options.seed = value
                    .parse()
                    .map_err(|_| format!("--seed needs a number, got {value}"))?;
            }
            "--repeat-penalty" => {
                let value = next_value(&mut args, "--repeat-penalty")?;
                options.repeat_penalty = value
                    .parse()
                    .map_err(|_| format!("--repeat-penalty needs a number, got {value}"))?;
            }
            "--repeat-last-n" => {
                let value = next_value(&mut args, "--repeat-last-n")?;
                options.repeat_last_n = value
                    .parse()
                    .map_err(|_| format!("--repeat-last-n needs a number, got {value}"))?;
            }
            "--ctx" => {
                let value = next_value(&mut args, "--ctx")?;
                let parsed: usize = value
                    .parse()
                    .map_err(|_| format!("--ctx needs a number, got {value}"))?;
                options.ctx = Some(parsed);
            }
            "--system" => options.system = Some(next_value(&mut args, "--system")?),
            "--prompt-file" => {
                options.prompt_file = Some(PathBuf::from(next_value(&mut args, "--prompt-file")?))
            }
            "--stop" => options.stop.push(next_value(&mut args, "--stop")?),
            "--dialog" => options.dialog = true,
            "--raw" => options.raw = true,
            "--stdin" => options.stdin = true,
            "--ids" => options.ids = true,
            "--think" => options.think = true,
            other => words.push(other.to_string()),
        }
    }
    options.text = words.join(" ");
    prompt::validate(&options.text, options.prompt_file.as_deref(), options.stdin)?;
    Ok(options)
}

fn next_value<I: Iterator<Item = String>>(args: &mut I, flag: &str) -> Result<String, String> {
    args.next().ok_or_else(|| format!("{flag} needs a value"))
}

fn usage_error(message: &str) -> ExitCode {
    eprintln!("{message}");
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

fn missing_path() -> ExitCode {
    eprintln!("missing model path");
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_excessive_max_tokens() {
        let too_many = vec![
            String::from("--max-tokens"),
            (MAX_MAX_TOKENS + 1).to_string(),
            String::from("hello"),
        ];
        assert!(chat_options(too_many.into_iter()).is_err());
        let allowed = vec![
            String::from("--max-tokens"),
            String::from("16"),
            String::from("hello"),
        ];
        assert!(chat_options(allowed.into_iter()).is_ok());
    }
}
