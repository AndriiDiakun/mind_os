use std::io::Write;
use std::time::{Duration, Instant};

use mindlm_core::model::Model;
use mindlm_core::sampler::Sampler;
use mindlm_core::tokenizer::Tokenizer;

pub struct Generated {
    pub tokens: Vec<u32>,
    pub text: String,
    pub time: Duration,
}

pub struct Settings<'a> {
    pub sampler: &'a mut Sampler,
    pub stop: &'a [u32],
    pub max_tokens: usize,
}

pub fn run<W: Write>(
    model: &mut Model<'static>,
    tokenizer: &Tokenizer,
    logits: &mut [f32],
    recent: &mut Vec<u32>,
    settings: Settings<'_>,
    out: &mut W,
) -> Result<Generated, String> {
    let window = settings.sampler.repeat_window();
    let started = Instant::now();
    let mut decoder = tokenizer.stream();
    let mut tokens = Vec::new();
    let mut text = String::new();

    for step in 0..settings.max_tokens {
        let next = settings
            .sampler
            .pick_with_history(logits, recent)
            .map_err(|error| error.to_string())?;
        if settings.stop.contains(&next) {
            break;
        }
        tokens.push(next);
        recent.push(next);
        trim(recent, window);
        let piece = decoder.push(next);
        write(out, &piece)?;
        text.push_str(&piece);
        model.forward(next).map_err(|error| error.to_string())?;
        if step + 1 < settings.max_tokens {
            model.logits(logits).map_err(|error| error.to_string())?;
        }
    }

    let tail = decoder.finish();
    write(out, &tail)?;
    text.push_str(&tail);
    Ok(Generated {
        tokens,
        text,
        time: started.elapsed(),
    })
}

fn write<W: Write>(out: &mut W, text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Ok(());
    }
    out.write_all(text.as_bytes())
        .map_err(|error| format!("cannot write output: {error}"))?;
    out.flush()
        .map_err(|error| format!("cannot write output: {error}"))
}

fn trim(recent: &mut Vec<u32>, window: usize) {
    if window == 0 {
        recent.clear();
        return;
    }
    if recent.len() > window {
        let start = recent.len() - window;
        recent.drain(..start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_to_the_window() {
        let mut recent = vec![1, 2, 3, 4, 5];
        trim(&mut recent, 2);
        assert_eq!(recent, [4, 5]);
    }

    #[test]
    fn keeps_a_short_history() {
        let mut recent = vec![1, 2];
        trim(&mut recent, 4);
        assert_eq!(recent, [1, 2]);
    }

    #[test]
    fn clears_when_the_window_is_zero() {
        let mut recent = vec![1, 2];
        trim(&mut recent, 0);
        assert!(recent.is_empty());
    }
}
