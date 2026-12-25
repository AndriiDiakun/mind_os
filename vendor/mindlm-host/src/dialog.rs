use mindlm_core::tokenizer::Tokenizer;

use crate::chatml::{self, Role};

#[derive(Clone)]
struct Turn {
    role: Role,
    text: String,
}

#[derive(Debug)]
pub enum Plan {
    Continue(Vec<u32>),
    Restart(Vec<u32>),
}

pub struct Dialog {
    system: Option<String>,
    turns: Vec<Turn>,
    started: bool,
}

impl Dialog {
    pub fn new(system: Option<String>) -> Self {
        Self {
            system,
            turns: Vec::new(),
            started: false,
        }
    }

    pub fn plan(
        &mut self,
        tokenizer: &Tokenizer,
        prompt: &str,
        used: usize,
        capacity: usize,
        reserve: usize,
    ) -> Result<Plan, String> {
        self.plan_with(prompt, used, capacity, reserve, |text| {
            tokenizer.encode_to_vec(text)
        })
    }

    fn plan_with<F>(
        &mut self,
        prompt: &str,
        used: usize,
        capacity: usize,
        reserve: usize,
        encode: F,
    ) -> Result<Plan, String>
    where
        F: Fn(&str) -> Vec<u32>,
    {
        let delta = if self.started {
            encode(&chatml::continuation(prompt))
        } else {
            encode(&chatml::prompt(self.system.as_deref(), prompt))
        };
        if used + delta.len() + reserve <= capacity {
            return Ok(Plan::Continue(delta));
        }

        let mut turns = self.turns.clone();
        loop {
            let tokens = encode(&transcript(self.system.as_deref(), &turns, prompt));
            if tokens.len() + reserve <= capacity {
                self.turns = turns;
                return Ok(Plan::Restart(tokens));
            }
            if turns.is_empty() {
                return Err(format!(
                    "the conversation needs {} tokens but --ctx is {capacity}",
                    tokens.len() + reserve
                ));
            }
            let drop = turns.len().min(2);
            turns.drain(..drop);
        }
    }

    pub fn complete(&mut self, prompt: &str, answer: &str) {
        self.turns.push(Turn {
            role: Role::User,
            text: prompt.to_string(),
        });
        self.turns.push(Turn {
            role: Role::Assistant,
            text: answer.to_string(),
        });
        self.started = true;
    }

    pub fn reset(&mut self) {
        self.turns.clear();
        self.started = false;
    }
}

fn transcript(system: Option<&str>, turns: &[Turn], prompt: &str) -> String {
    let mut out = String::new();
    if let Some(system) = system {
        out.push_str(&chatml::turn(Role::System, system));
    }
    for turn in turns {
        out.push_str(&chatml::turn(turn.role, &turn.text));
    }
    out.push_str(&chatml::continuation(prompt));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(text: &str) -> Vec<u32> {
        text.bytes().map(u32::from).collect()
    }

    fn text(tokens: &[u32]) -> String {
        String::from_utf8(tokens.iter().map(|&token| token as u8).collect()).expect("utf8")
    }

    fn plan(
        dialog: &mut Dialog,
        prompt: &str,
        used: usize,
        capacity: usize,
        reserve: usize,
    ) -> Plan {
        dialog
            .plan_with(prompt, used, capacity, reserve, encode)
            .expect("plan")
    }

    #[test]
    fn first_turn_is_a_full_prompt() {
        let mut dialog = Dialog::new(None);
        match plan(&mut dialog, "Hi", 0, 1024, 16) {
            Plan::Continue(tokens) => {
                assert_eq!(text(&tokens), chatml::prompt(None, "Hi"));
            }
            Plan::Restart(_) => panic!("unexpected restart"),
        }
    }

    #[test]
    fn later_turns_continue_from_the_cache() {
        let mut dialog = Dialog::new(Some(String::from("Rules")));
        dialog.complete("Hi", "Hello");
        match plan(&mut dialog, "Next", 0, 1024, 16) {
            Plan::Continue(tokens) => {
                assert_eq!(text(&tokens), chatml::continuation("Next"));
            }
            Plan::Restart(_) => panic!("unexpected restart"),
        }
    }

    #[test]
    fn evicts_the_oldest_turn_and_restarts() {
        let system = Some(String::from("Rules"));
        let mut dialog = Dialog::new(system.clone());
        dialog.complete("first", "one");
        dialog.complete("second", "two");

        let kept = &dialog.turns[2..];
        let expected = transcript(system.as_deref(), kept, "third");
        let capacity = encode(&expected).len() + 16;

        match plan(&mut dialog, "third", usize::MAX / 2, capacity, 16) {
            Plan::Restart(tokens) => assert_eq!(text(&tokens), expected),
            Plan::Continue(_) => panic!("unexpected continue"),
        }
        assert_eq!(dialog.turns.len(), 2);
        assert_eq!(dialog.turns[0].text, "second");
    }

    #[test]
    fn keeps_the_system_turn_while_evicting() {
        let system = Some(String::from("Rules"));
        let mut dialog = Dialog::new(system.clone());
        dialog.complete("first", "one");

        let expected = transcript(system.as_deref(), &[], "second");
        let capacity = encode(&expected).len() + 16;
        match plan(&mut dialog, "second", usize::MAX / 2, capacity, 16) {
            Plan::Restart(tokens) => assert_eq!(text(&tokens), expected),
            Plan::Continue(_) => panic!("unexpected continue"),
        }
        assert!(dialog.turns.is_empty());
    }

    #[test]
    fn reports_a_context_window_that_cannot_hold_the_turn() {
        let mut dialog = Dialog::new(None);
        let error = dialog
            .plan_with("Hi", 0, 4, 16, encode)
            .expect_err("should not fit");
        assert!(error.contains("--ctx is 4"), "{error}");
    }

    #[test]
    fn reset_keeps_the_system_turn() {
        let mut dialog = Dialog::new(Some(String::from("Rules")));
        dialog.complete("Hi", "Hello");
        dialog.reset();
        match plan(&mut dialog, "Again", 0, 1024, 16) {
            Plan::Continue(tokens) => {
                assert_eq!(
                    text(&tokens),
                    chatml::prompt(Some("Rules"), "Again"),
                    "the system turn survives"
                );
            }
            Plan::Restart(_) => panic!("unexpected restart"),
        }
    }
}
