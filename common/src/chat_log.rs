extern crate alloc;

use alloc::format;
use alloc::string::String;

pub struct TurnLog<'a> {
    pub prompt: &'a str,
    pub response: &'a str,
    pub prefill_tokens: usize,
    pub prefill_ms: u64,
    pub generated: usize,
    pub elapsed_ms: u64,
    pub context_used: usize,
    pub context_capacity: usize,
    pub ids: &'a [u32],
    pub show_ids: bool,
}

pub fn extract_log_option(raw: &str) -> (String, Option<String>) {
    let mut rest = String::new();
    let mut log = None;
    let mut expect = false;
    for token in raw.split_whitespace() {
        if expect {
            log = Some(String::from(token));
            expect = false;
            continue;
        }
        if token == "-l" || token == "--log" {
            expect = true;
            continue;
        }
        if !rest.is_empty() {
            rest.push(' ');
        }
        rest.push_str(token);
    }
    (rest, log)
}

pub fn format_turn(turn: &TurnLog<'_>) -> String {
    let mut out = String::new();
    out.push_str("\n--- turn ---\n");
    out.push_str("prompt: ");
    out.push_str(turn.prompt);
    out.push('\n');
    out.push_str(&format!(
        "prefill: {} tokens, {}.{:02} s\n",
        turn.prefill_tokens,
        turn.prefill_ms / 1000,
        (turn.prefill_ms % 1000) / 10
    ));
    out.push_str(&format!(
        "generated: {} tokens, {}.{:02} s\n",
        turn.generated,
        turn.elapsed_ms / 1000,
        (turn.elapsed_ms % 1000) / 10
    ));
    if turn.generated > 0 && turn.elapsed_ms > 0 {
        let tenths = turn.generated as u64 * 10_000 / turn.elapsed_ms;
        out.push_str(&format!("speed: {}.{} tok/s\n", tenths / 10, tenths % 10));
    }
    out.push_str(&format!(
        "context: {} / {} tokens\n",
        turn.context_used, turn.context_capacity
    ));
    if turn.show_ids {
        out.push_str("ids:");
        for id in turn.ids {
            out.push_str(&format!(" {id}"));
        }
        out.push('\n');
    }
    out.push_str("response:\n");
    out.push_str(turn.response);
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_log_option_from_any_position() {
        let (rest, log) = extract_log_option("MODEL.GGUF -v -n 128 --ids --log LOGS\\RUN1.TXT");
        assert_eq!(rest, "MODEL.GGUF -v -n 128 --ids");
        assert_eq!(log.as_deref(), Some("LOGS\\RUN1.TXT"));
        let (rest, log) = extract_log_option("-l OUT.TXT MODEL.GGUF --ids");
        assert_eq!(rest, "MODEL.GGUF --ids");
        assert_eq!(log.as_deref(), Some("OUT.TXT"));
    }

    #[test]
    fn formats_turn_with_speed_context_and_ids() {
        let text = format_turn(&TurnLog {
            prompt: "add",
            response: "answer",
            prefill_tokens: 16,
            prefill_ms: 330,
            generated: 128,
            elapsed_ms: 4310,
            context_used: 144,
            context_capacity: 2048,
            ids: &[1, 2],
            show_ids: true,
        });
        assert!(text.contains("prompt: add\n"));
        assert!(text.contains("prefill: 16 tokens, 0.33 s\n"));
        assert!(text.contains("generated: 128 tokens, 4.31 s\n"));
        assert!(text.contains("speed: 29.6 tok/s\n"));
        assert!(text.contains("context: 144 / 2048 tokens\n"));
        assert!(text.contains("ids: 1 2\n"));
        assert!(text.contains("response:\nanswer\n"));
    }
}
