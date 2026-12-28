use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use mindlm_core::gguf::Gguf;
use mindlm_core::model::{resolve_capacity, Config, Model};
use mindlm_core::quant::backend;
use mindlm_core::sampler::Sampler;
use mindlm_core::source::TensorSource;
use mindlm_core::tokenizer::Tokenizer;

use crate::chatml::ChatFormat;
use crate::dialog::{Dialog, Plan};
use crate::generate;
use crate::load;
use crate::prompt;
use crate::stops;

const HOST_MEMORY_LIMIT: u64 = 24 * 1024 * 1024 * 1024;

pub struct Options {
    pub max_tokens: usize,
    pub temperature: f32,
    pub top_p: Option<f32>,
    pub top_k: Option<usize>,
    pub seed: u64,
    pub repeat_penalty: f32,
    pub repeat_last_n: usize,
    pub ctx: Option<usize>,
    pub system: Option<String>,
    pub prompt_file: Option<PathBuf>,
    pub stop: Vec<String>,
    pub raw: bool,
    pub stdin: bool,
    pub ids: bool,
    pub dialog: bool,
    pub think: bool,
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
    let format = match ChatFormat::from_gguf(&gguf) {
        Ok(format) => format,
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            return ExitCode::from(1);
        }
    };
    match generate_text(&gguf, &tokenizer, format, options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(1)
        }
    }
}

fn generate_text<S: TensorSource>(
    gguf: &Gguf<S>,
    tokenizer: &Tokenizer,
    format: ChatFormat,
    options: &Options,
) -> Result<(), String> {
    if options.max_tokens == 0 {
        return Err(String::from("--max-tokens must be at least 1"));
    }
    if options.dialog {
        dialog_mode(gguf, tokenizer, format, options)
    } else {
        single_shot(gguf, tokenizer, format, options)
    }
}

fn single_shot<S: TensorSource>(
    gguf: &Gguf<S>,
    tokenizer: &Tokenizer,
    format: ChatFormat,
    options: &Options,
) -> Result<(), String> {
    let source = prompt::resolve(&options.text, options.prompt_file.as_deref(), options.stdin)?;
    let user = prompt::read(&source)?;
    prompt::require_text(&user)?;
    let mut sampler = build_sampler(options)?;
    let stops = stops::collect(tokenizer, format, &options.stop)?;
    let text = if options.raw {
        user
    } else {
        format.prompt_with(options.system.as_deref(), &user, options.think)
    };
    let tokens = tokenizer.encode_to_vec(&text);
    if tokens.is_empty() {
        return Err(String::from("the prompt encodes to no tokens"));
    }

    let config = Config::from_gguf(gguf).map_err(|error| error.to_string())?;
    let capacity =
        single_shot_capacity(&config, tokens.len(), options.max_tokens, options.ctx)?;
    let mut model = Model::load(gguf, capacity).map_err(|error| error.to_string())?;
    let mut logits = model.logits_buffer().map_err(|error| error.to_string())?;
    let mut recent = Vec::new();
    remember(&mut recent, &tokens, options.repeat_last_n);

    let prefill_started = Instant::now();
    model
        .forward_batch(&tokens)
        .map_err(|error| error.to_string())?;
    model
        .logits(&mut logits)
        .map_err(|error| error.to_string())?;
    let prefill_time = prefill_started.elapsed();

    let mut stdout = std::io::stdout();
    let generated = generate::run(
        &mut model,
        tokenizer,
        &mut logits,
        &mut recent,
        generate::Settings {
            sampler: &mut sampler,
            stop: &stops,
            max_tokens: options.max_tokens,
        },
        &mut stdout,
    )?;
    println!();
    if options.ids {
        println!("{}", ids_text(&generated.tokens));
    }
    eprintln!("backend    : {}", backend());
    eprintln!(
        "prompt     : {} tokens, prefill {}",
        tokens.len(),
        time_text(prefill_time)
    );
    eprintln!(
        "generated  : {} tokens, {} ({:.2} tok/s)",
        generated.tokens.len(),
        time_text(generated.time),
        rate(generated.tokens.len(), generated.time)
    );
    Ok(())
}

fn dialog_mode<S: TensorSource>(
    gguf: &Gguf<S>,
    tokenizer: &Tokenizer,
    format: ChatFormat,
    options: &Options,
) -> Result<(), String> {
    if options.raw {
        return Err(String::from("--raw cannot be used with --dialog"));
    }
    if options.stdin {
        return Err(String::from("--stdin cannot be used with --dialog"));
    }
    let config = Config::from_gguf(gguf).map_err(|error| error.to_string())?;
    let capacity = resolve_capacity(&config, options.ctx, HOST_MEMORY_LIMIT)
        .map_err(|error| error.to_string())?;
    let trailer = tokenizer.encode_to_vec(format.turn_end());
    let reserve = options
        .max_tokens
        .checked_add(trailer.len())
        .ok_or_else(|| String::from("--max-tokens is too large"))?;
    if reserve >= capacity {
        return Err(String::from("--ctx must be larger than --max-tokens"));
    }
    let stops = stops::collect(tokenizer, format, &options.stop)?;
    let sampler = build_sampler(options)?;

    let mut model = Model::load(gguf, capacity).map_err(|error| error.to_string())?;
    let logits = model.logits_buffer().map_err(|error| error.to_string())?;
    let mut session = Session {
        model: &mut model,
        tokenizer,
        sampler,
        options,
        dialog: Dialog::new(options.system.clone(), format, options.think),
        stops,
        trailer,
        logits,
        recent: Vec::new(),
        capacity,
    };

    let source = prompt::resolve(&options.text, options.prompt_file.as_deref(), options.stdin)?;
    let first = prompt::read(&source)?;
    let mut pending = if first.trim().is_empty() {
        None
    } else {
        Some(first)
    };
    if pending.is_none() {
        eprintln!("dialog: type /exit to quit, /reset to clear the context");
    }

    loop {
        let prompt = match pending.take() {
            Some(prompt) => prompt,
            None => match read_turn()? {
                Some(prompt) => prompt,
                None => break,
            },
        };
        let prompt = prompt.trim();
        if prompt.is_empty() {
            continue;
        }
        if prompt == "/exit" || prompt == "/quit" {
            break;
        }
        if prompt == "/reset" {
            session.reset();
            eprintln!("context reset");
            continue;
        }
        session.turn(prompt)?;
    }
    Ok(())
}

struct Session<'a> {
    model: &'a mut Model<'static>,
    tokenizer: &'a Tokenizer,
    sampler: Sampler,
    options: &'a Options,
    dialog: Dialog,
    stops: Vec<u32>,
    trailer: Vec<u32>,
    logits: Vec<f32>,
    recent: Vec<u32>,
    capacity: usize,
}

impl Session<'_> {
    fn turn(&mut self, prompt: &str) -> Result<(), String> {
        let reserve = self
            .options
            .max_tokens
            .checked_add(self.trailer.len())
            .ok_or_else(|| String::from("--max-tokens is too large"))?;
        let plan = self.dialog.plan(
            self.tokenizer,
            prompt,
            self.model.position(),
            self.capacity,
            reserve,
        )?;

        let prefill_started = Instant::now();
        let prefilled = match plan {
            Plan::Continue(tokens) => {
                self.model
                    .forward_batch(&tokens)
                    .map_err(|error| error.to_string())?;
                remember(&mut self.recent, &tokens, self.options.repeat_last_n);
                tokens.len()
            }
            Plan::Restart(tokens) => {
                self.model.reset();
                self.recent.clear();
                self.model
                    .forward_batch(&tokens)
                    .map_err(|error| error.to_string())?;
                remember(&mut self.recent, &tokens, self.options.repeat_last_n);
                tokens.len()
            }
        };
        self.model
            .logits(&mut self.logits)
            .map_err(|error| error.to_string())?;
        let prefill_time = prefill_started.elapsed();

        let room = self
            .capacity
            .saturating_sub(self.model.position() + self.trailer.len());
        let limit = self.options.max_tokens.min(room);
        if limit == 0 {
            return Err(String::from("no room left in the context window"));
        }

        let mut stdout = std::io::stdout();
        let generated = generate::run(
            self.model,
            self.tokenizer,
            &mut self.logits,
            &mut self.recent,
            generate::Settings {
                sampler: &mut self.sampler,
                stop: &self.stops,
                max_tokens: limit,
            },
            &mut stdout,
        )?;
        println!();
        if self.options.ids {
            println!("{}", ids_text(&generated.tokens));
        }
        self.model
            .forward_batch(&self.trailer)
            .map_err(|error| error.to_string())?;
        remember(&mut self.recent, &self.trailer, self.options.repeat_last_n);
        self.dialog.complete(prompt, &generated.text);

        eprintln!("backend    : {}", backend());
        eprintln!(
            "context    : {} tokens, prefill {prefilled} new in {}",
            self.model.position(),
            time_text(prefill_time)
        );
        eprintln!(
            "generated  : {} tokens, {} ({:.2} tok/s)",
            generated.tokens.len(),
            time_text(generated.time),
            rate(generated.tokens.len(), generated.time)
        );
        Ok(())
    }

    fn reset(&mut self) {
        self.model.reset();
        self.dialog.reset();
        self.recent.clear();
    }
}

fn build_sampler(options: &Options) -> Result<Sampler, String> {
    let mut sampler = Sampler::new(options.temperature, options.top_k, options.seed)
        .map_err(|error| error.to_string())?;
    if let Some(top_p) = options.top_p {
        sampler = sampler.with_top_p(top_p).map_err(|error| error.to_string())?;
    }
    sampler
        .with_repeat_penalty(options.repeat_penalty, options.repeat_last_n)
        .map_err(|error| error.to_string())
}

fn remember(recent: &mut Vec<u32>, tokens: &[u32], keep: usize) {
    if keep == 0 {
        return;
    }
    recent.extend_from_slice(tokens);
    if recent.len() > keep {
        let start = recent.len() - keep;
        recent.drain(..start);
    }
}

fn read_turn() -> Result<Option<String>, String> {
    eprint!("mindlm> ");
    std::io::stderr()
        .flush()
        .map_err(|error| format!("cannot write the prompt: {error}"))?;
    let mut line = String::new();
    let read = std::io::stdin()
        .read_line(&mut line)
        .map_err(|error| format!("cannot read stdin: {error}"))?;
    if read == 0 {
        eprintln!();
        return Ok(None);
    }
    Ok(Some(line))
}

fn ids_text(ids: &[u32]) -> String {
    let mut out = String::from("ids        :");
    for id in ids {
        out.push(' ');
        out.push_str(&id.to_string());
    }
    out
}

fn time_text(time: Duration) -> String {
    format!("{:.2} s", time.as_secs_f64())
}

fn rate(count: usize, time: Duration) -> f64 {
    let seconds = time.as_secs_f64();
    if seconds > 0.0 {
        count as f64 / seconds
    } else {
        0.0
    }
}

fn single_shot_capacity(
    config: &Config,
    prompt_tokens: usize,
    max_tokens: usize,
    ctx: Option<usize>,
) -> Result<usize, String> {
    let needed = prompt_tokens
        .checked_add(max_tokens)
        .ok_or_else(|| String::from("prompt and reply length overflows"))?;
    match ctx {
        Some(requested) => {
            let capacity = resolve_capacity(config, Some(requested), HOST_MEMORY_LIMIT)
                .map_err(|error| error.to_string())?;
            if needed > capacity {
                return Err(format!(
                    "--ctx {capacity} is smaller than the prompt and reply ({needed} tokens)"
                ));
            }
            Ok(capacity)
        }
        None => resolve_capacity(config, Some(needed), HOST_MEMORY_LIMIT)
            .map_err(|error| error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mindlm_core::model::{Activation, Architecture, RopeScaling};

    fn config(context_length: Option<usize>) -> Config {
        Config {
            architecture: Architecture::Llama,
            layers: 1,
            hidden: 4,
            context_length,
            feed_forward: 8,
            heads: 2,
            heads_kv: 1,
            head_dim: 2,
            q_dim: 4,
            vocab: 8,
            rms_epsilon: 1e-6,
            rope_theta: 10_000.0,
            rope_scaling: RopeScaling::None,
            rope_local_theta: 10_000.0,
            rope_local_scaling: RopeScaling::None,
            activation: Activation::Silu,
            embedding_scale: 1.0,
            attention_scale: 0.5,
            qk_norm: false,
            post_norms: false,
            sliding_window: 0,
            sliding_pattern: 0,
            attn_logit_softcapping: None,
            final_logit_softcapping: None,
        }
    }

    #[test]
    fn rejects_overflowing_prompt_and_reply_length() {
        let config = config(Some(2048));
        assert!(single_shot_capacity(&config, 10, usize::MAX, None).is_err());
        assert!(single_shot_capacity(&config, 10, usize::MAX, Some(2048)).is_err());
    }

    #[test]
    fn validates_single_shot_capacity() {
        let config = config(Some(128));
        assert!(single_shot_capacity(&config, 10, 1 << 40, None).is_err());
        assert_eq!(single_shot_capacity(&config, 10, 16, None), Ok(26));
        assert_eq!(single_shot_capacity(&config, 10, 16, Some(128)), Ok(128));
        assert!(single_shot_capacity(&config, 10, 16, Some(8)).is_err());
        assert!(single_shot_capacity(&config, 10, 1 << 40, Some(128)).is_err());
    }

    #[test]
    fn bounds_capacity_without_context_metadata() {
        let config = config(None);
        assert!(single_shot_capacity(&config, 10, 1 << 40, None).is_err());
        assert!(single_shot_capacity(&config, 10, 1 << 40, Some(1 << 40)).is_err());
        assert!(single_shot_capacity(&config, 10, 16, None).is_ok());
    }
}
