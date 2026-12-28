use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::gguf::Gguf;
use crate::model::Architecture;
use crate::sampling::SamplingProfile;
use crate::source::TensorSource;
use crate::tokenizer::Tokenizer;

const CHATML_STOPS: &[&str] = &["<|im_end|>", "<|im_start|>", "<|endoftext|>"];
const LLAMA3_STOPS: &[&str] = &["<|eot_id|>", "<|end_of_text|>", "<|eom_id|>"];
const GEMMA3_STOPS: &[&str] = &["<end_of_turn>", "<eos>", "<bos>", "<start_of_turn>"];
const MISTRAL_STOPS: &[&str] = &["</s>", "[INST]", "<s>"];
const DEEPSEEK_BOS: &str = "<｜begin▁of▁sentence｜>";
const DEEPSEEK_EOS: &str = "<｜end▁of▁sentence｜>";
const DEEPSEEK_USER: &str = "<｜User｜>";
const DEEPSEEK_ASSISTANT: &str = "<｜Assistant｜>";
const DEEPSEEK_STOPS: &[&str] = &[DEEPSEEK_EOS, DEEPSEEK_USER, DEEPSEEK_ASSISTANT];
const THINK_END: &str = "</think>";
const SMOLLM2_SYSTEM: &str =
    "You are a helpful AI assistant named SmolLM, trained by Hugging Face";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    System,
    User,
    Assistant,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChatFormat {
    ChatMl,
    Qwen3,
    Llama3,
    Gemma3,
    Mistral,
    Phi4,
    SmolLm2,
    DeepSeek,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThinkingMode {
    None,
    Optional,
    Always,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ChatError {
    MissingMetadata(&'static str),
    UnsupportedArchitecture(String),
    MissingToken(&'static str),
}

impl fmt::Display for ChatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingMetadata(key) => write!(f, "metadata {key} is missing"),
            Self::UnsupportedArchitecture(name) => {
                write!(
                    f,
                    "chat format for architecture {name} is not supported\nsupported architectures:"
                )?;
                for architecture in Architecture::ALL {
                    write!(f, "\n  {}", architecture.name())?;
                }
                Ok(())
            }
            Self::MissingToken(token) => write!(f, "the model has no {token} token"),
        }
    }
}

impl ChatFormat {
    pub fn for_architecture(architecture: Architecture) -> Self {
        match architecture {
            Architecture::Qwen2 => Self::ChatMl,
            Architecture::Qwen3 => Self::Qwen3,
            Architecture::Llama => Self::Llama3,
            Architecture::Gemma3 => Self::Gemma3,
            Architecture::Phi3 => Self::Phi4,
        }
    }

    pub fn from_gguf<S: TensorSource>(gguf: &Gguf<S>) -> Result<Self, ChatError> {
        let name = gguf
            .find_str("general.architecture")
            .ok_or(ChatError::MissingMetadata("general.architecture"))?;
        let architecture = Architecture::from_name(name)
            .ok_or_else(|| ChatError::UnsupportedArchitecture(String::from(name)))?;
        if let Some(template) = gguf.find_str("tokenizer.chat_template") {
            if let Some(format) = Self::from_template(template, architecture) {
                return Ok(format);
            }
        }
        match gguf.find_str("tokenizer.ggml.pre") {
            Some("tekken") => return Ok(Self::Mistral),
            Some("deepseek-r1-qwen") => return Ok(Self::DeepSeek),
            _ => {}
        }
        Ok(Self::for_architecture(architecture))
    }

    fn from_template(template: &str, architecture: Architecture) -> Option<Self> {
        if template.contains("<|im_sep|>") {
            return Some(Self::Phi4);
        }
        if template.contains("assistant named SmolLM") {
            return Some(Self::SmolLm2);
        }
        if template.contains(DEEPSEEK_USER) && template.contains(DEEPSEEK_ASSISTANT) {
            return Some(Self::DeepSeek);
        }
        if template.contains("<|start_header_id|>") {
            return Some(Self::Llama3);
        }
        if template.contains("<start_of_turn>") {
            return Some(Self::Gemma3);
        }
        if template.contains("[INST]") {
            return Some(Self::Mistral);
        }
        if template.contains("<|im_start|>") {
            return Some(if architecture == Architecture::Qwen3 {
                Self::Qwen3
            } else {
                Self::ChatMl
            });
        }
        None
    }

    pub fn supports_thinking(self) -> bool {
        self.thinking_mode() == ThinkingMode::Optional
    }

    pub fn thinking_mode(self) -> ThinkingMode {
        match self {
            Self::Qwen3 => ThinkingMode::Optional,
            Self::DeepSeek => ThinkingMode::Always,
            Self::ChatMl
            | Self::Llama3
            | Self::Gemma3
            | Self::Mistral
            | Self::Phi4
            | Self::SmolLm2 => ThinkingMode::None,
        }
    }

    pub fn sampling_profile(self, thinking: bool, size_label: Option<&str>) -> SamplingProfile {
        match self {
            Self::ChatMl => {
                let repeat_penalty = if size_label == Some("7B") { 1.1 } else { 1.05 };
                SamplingProfile::new(0.7, 0.8, Some(20), 42, repeat_penalty, 96)
            }
            Self::Qwen3 if thinking => SamplingProfile::new(0.6, 0.95, Some(20), 42, 1.0, 96),
            Self::Qwen3 => SamplingProfile::new(0.7, 0.8, Some(20), 42, 1.0, 96),
            Self::Llama3 => SamplingProfile::new(0.6, 0.9, None, 42, 1.0, 96),
            Self::Gemma3 => SamplingProfile::new(1.0, 0.95, Some(64), 42, 1.0, 96),
            Self::Mistral => SamplingProfile::new(0.0, 1.0, None, 42, 1.0, 96),
            Self::Phi4 => SamplingProfile::new(0.0, 1.0, None, 42, 1.0, 96),
            Self::SmolLm2 => SamplingProfile::new(0.2, 0.9, None, 42, 1.0, 96),
            Self::DeepSeek => SamplingProfile::new(0.6, 0.95, None, 42, 1.0, 96),
        }
    }

    pub fn sampling_name(self) -> &'static str {
        match self {
            Self::ChatMl => "qwen2.5",
            Self::Qwen3 => "qwen3",
            Self::Llama3 => "llama3",
            Self::Gemma3 => "gemma3",
            Self::Mistral => "mistral",
            Self::Phi4 => "phi4",
            Self::SmolLm2 => "smollm2",
            Self::DeepSeek => "deepseek",
        }
    }

    pub fn bos(self) -> &'static str {
        match self {
            Self::ChatMl | Self::Qwen3 | Self::Phi4 | Self::SmolLm2 => "",
            Self::Llama3 => "<|begin_of_text|>",
            Self::Gemma3 => "<bos>",
            Self::Mistral => "<s>",
            Self::DeepSeek => DEEPSEEK_BOS,
        }
    }

    pub fn turn_end(self) -> &'static str {
        match self {
            Self::ChatMl | Self::Qwen3 | Self::SmolLm2 => "<|im_end|>\n",
            Self::Llama3 => "<|eot_id|>",
            Self::Gemma3 => "<end_of_turn>\n",
            Self::Mistral => "</s>",
            Self::Phi4 => "<|im_end|>",
            Self::DeepSeek => DEEPSEEK_EOS,
        }
    }

    pub fn stop_markers(self) -> &'static [&'static str] {
        match self {
            Self::ChatMl | Self::Qwen3 | Self::Phi4 | Self::SmolLm2 => CHATML_STOPS,
            Self::Llama3 => LLAMA3_STOPS,
            Self::Gemma3 => GEMMA3_STOPS,
            Self::Mistral => MISTRAL_STOPS,
            Self::DeepSeek => DEEPSEEK_STOPS,
        }
    }

    pub fn header(self, role: Role) -> String {
        match self {
            Self::ChatMl | Self::Qwen3 | Self::SmolLm2 => {
                format!("<|im_start|>{}\n", role.name())
            }
            Self::Phi4 => format!("<|im_start|>{}<|im_sep|>", role.name()),
            Self::Llama3 => {
                format!("<|start_header_id|>{}<|end_header_id|>\n\n", role.name())
            }
            Self::Gemma3 => match role {
                Role::Assistant => String::from("<start_of_turn>model\n"),
                Role::System | Role::User => String::from("<start_of_turn>user\n"),
            },
            Self::Mistral => match role {
                Role::System | Role::User => String::from("[INST]"),
                Role::Assistant => String::new(),
            },
            Self::DeepSeek => match role {
                Role::System => String::new(),
                Role::User => String::from(DEEPSEEK_USER),
                Role::Assistant => String::from(DEEPSEEK_ASSISTANT),
            },
        }
    }

    pub fn turn(self, role: Role, text: &str) -> String {
        if self == Self::Mistral {
            return match role {
                Role::User => format!("[INST]{text}[/INST]"),
                Role::Assistant => format!("{text}</s>"),
                Role::System => format!("{text}\n\n"),
            };
        }
        if self == Self::DeepSeek {
            return match role {
                Role::System => String::from(text),
                Role::User => format!("{DEEPSEEK_USER}{text}"),
                Role::Assistant => {
                    let answer = match text.rsplit_once(THINK_END) {
                        Some((_, answer)) => answer,
                        None => text,
                    };
                    format!("{DEEPSEEK_ASSISTANT}{answer}{DEEPSEEK_EOS}")
                }
            };
        }
        format!("{}{text}{}", self.header(role), self.turn_end())
    }

    fn assistant_header(self, thinking: bool) -> String {
        let mut out = self.header(Role::Assistant);
        if self == Self::Qwen3 && !thinking {
            out.push_str("<think>\n\n</think>\n\n");
        }
        out
    }

    pub fn continuation(self, user: &str) -> String {
        self.continuation_with(user, false)
    }

    pub fn continuation_with(self, user: &str, thinking: bool) -> String {
        let mut out = self.turn(Role::User, user);
        out.push_str(&self.assistant_header(thinking));
        out
    }

    pub fn transcript(self, system: Option<&str>, turns: &[(Role, &str)], pending: &str) -> String {
        self.transcript_with(system, turns, pending, false)
    }

    pub fn transcript_with(
        self,
        system: Option<&str>,
        turns: &[(Role, &str)],
        pending: &str,
        thinking: bool,
    ) -> String {
        if self == Self::Mistral {
            let mut out = String::from("<s>");
            let mut first_user = true;
            for &(role, text) in turns {
                if role == Role::User && first_user {
                    out.push_str("[INST]");
                    if let Some(system) = system {
                        out.push_str(system);
                        out.push_str("\n\n");
                    }
                    out.push_str(text);
                    out.push_str("[/INST]");
                    first_user = false;
                } else {
                    out.push_str(&self.turn(role, text));
                }
            }
            out.push_str("[INST]");
            if first_user {
                if let Some(system) = system {
                    out.push_str(system);
                    out.push_str("\n\n");
                }
            }
            out.push_str(pending);
            out.push_str("[/INST]");
            return out;
        }
        let system = if self == Self::SmolLm2 && system.is_none() {
            Some(SMOLLM2_SYSTEM)
        } else {
            system
        };
        let mut out = String::from(self.bos());
        if let Some(system) = system {
            out.push_str(&self.turn(Role::System, system));
        }
        for &(role, text) in turns {
            out.push_str(&self.turn(role, text));
        }
        out.push_str(&self.continuation_with(pending, thinking));
        out
    }

    pub fn prompt(self, system: Option<&str>, user: &str) -> String {
        self.prompt_with(system, user, false)
    }

    pub fn prompt_with(self, system: Option<&str>, user: &str, thinking: bool) -> String {
        self.transcript_with(system, &[], user, thinking)
    }

    pub fn stop_ids(self, tokenizer: &Tokenizer) -> Result<Vec<u32>, ChatError> {
        let markers = self.stop_markers();
        let required = markers[0];
        let id = tokenizer
            .token_id(required)
            .ok_or(ChatError::MissingToken(required))?;
        let mut stops = Vec::with_capacity(markers.len() + 1);
        stops.push(id);
        for marker in &markers[1..] {
            if let Some(id) = tokenizer.token_id(marker) {
                if !stops.contains(&id) {
                    stops.push(id);
                }
            }
        }
        if let Some(id) = tokenizer.eos_token_id() {
            if !stops.contains(&id) {
                stops.push(id);
            }
        }
        Ok(stops)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_a_chatml_user_turn() {
        assert_eq!(
            ChatFormat::ChatMl.prompt(None, "Hi"),
            "<|im_start|>user\nHi<|im_end|>\n<|im_start|>assistant\n"
        );
        assert_eq!(
            ChatFormat::ChatMl.prompt(Some("Be brief"), "Hi"),
            "<|im_start|>system\nBe brief<|im_end|>\n<|im_start|>user\nHi<|im_end|>\n<|im_start|>assistant\n"
        );
        assert_eq!(
            ChatFormat::ChatMl.continuation("Next"),
            "<|im_start|>user\nNext<|im_end|>\n<|im_start|>assistant\n"
        );
    }

    #[test]
    fn wraps_a_llama3_user_turn() {
        assert_eq!(
            ChatFormat::Llama3.prompt(None, "Hi"),
            "<|begin_of_text|><|start_header_id|>user<|end_header_id|>\n\nHi<|eot_id|><|start_header_id|>assistant<|end_header_id|>\n\n"
        );
        assert_eq!(
            ChatFormat::Llama3.prompt(Some("Be brief"), "Hi"),
            "<|begin_of_text|><|start_header_id|>system<|end_header_id|>\n\nBe brief<|eot_id|><|start_header_id|>user<|end_header_id|>\n\nHi<|eot_id|><|start_header_id|>assistant<|end_header_id|>\n\n"
        );
        assert_eq!(
            ChatFormat::Llama3.continuation("Next"),
            "<|start_header_id|>user<|end_header_id|>\n\nNext<|eot_id|><|start_header_id|>assistant<|end_header_id|>\n\n"
        );
        assert_eq!(ChatFormat::Llama3.turn_end(), "<|eot_id|>");
    }

    #[test]
    fn formats_assistant_turns_for_restarts() {
        assert_eq!(
            ChatFormat::ChatMl.turn(Role::Assistant, "Hello"),
            "<|im_start|>assistant\nHello<|im_end|>\n"
        );
        assert_eq!(
            ChatFormat::Llama3.turn(Role::Assistant, "Hello"),
            "<|start_header_id|>assistant<|end_header_id|>\n\nHello<|eot_id|>"
        );
    }

    #[test]
    fn wraps_a_gemma3_conversation() {
        assert_eq!(
            ChatFormat::Gemma3.prompt(None, "Hi"),
            "<bos><start_of_turn>user\nHi<end_of_turn>\n<start_of_turn>model\n"
        );
        assert_eq!(
            ChatFormat::Gemma3.prompt(Some("Be brief"), "Hi"),
            "<bos><start_of_turn>user\nBe brief<end_of_turn>\n<start_of_turn>user\nHi<end_of_turn>\n<start_of_turn>model\n"
        );
        assert_eq!(
            ChatFormat::Gemma3.continuation("Next"),
            "<start_of_turn>user\nNext<end_of_turn>\n<start_of_turn>model\n"
        );
        assert_eq!(
            ChatFormat::Gemma3.turn(Role::Assistant, "Hello"),
            "<start_of_turn>model\nHello<end_of_turn>\n"
        );
        assert_eq!(ChatFormat::Gemma3.turn_end(), "<end_of_turn>\n");
    }

    #[test]
    fn wraps_a_mistral_conversation() {
        assert_eq!(
            ChatFormat::Mistral.prompt(None, "Hi"),
            "<s>[INST]Hi[/INST]"
        );
        assert_eq!(
            ChatFormat::Mistral.prompt(Some("Be brief"), "Hi"),
            "<s>[INST]Be brief\n\nHi[/INST]"
        );
        assert_eq!(
            ChatFormat::Mistral.continuation("Next"),
            "[INST]Next[/INST]"
        );
        assert_eq!(
            ChatFormat::Mistral.turn(Role::Assistant, "Hello"),
            "Hello</s>"
        );
        assert_eq!(ChatFormat::Mistral.turn_end(), "</s>");
        assert_eq!(
            ChatFormat::Mistral.transcript(
                Some("Rules"),
                &[
                    (Role::User, "First"),
                    (Role::Assistant, "One"),
                    (Role::User, "Second"),
                    (Role::Assistant, "Two"),
                ],
                "Third"
            ),
            "<s>[INST]Rules\n\nFirst[/INST]One</s>[INST]Second[/INST]Two</s>[INST]Third[/INST]"
        );
        assert_eq!(
            ChatFormat::ChatMl.transcript(
                Some("Rules"),
                &[(Role::User, "First"), (Role::Assistant, "One")],
                "Second"
            ),
            "<|im_start|>system\nRules<|im_end|>\n<|im_start|>user\nFirst<|im_end|>\n<|im_start|>assistant\nOne<|im_end|>\n<|im_start|>user\nSecond<|im_end|>\n<|im_start|>assistant\n"
        );
    }

    #[test]
    fn wraps_qwen3_with_thinking_control() {
        assert_eq!(
            ChatFormat::Qwen3.prompt_with(None, "Hi", false),
            "<|im_start|>user\nHi<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"
        );
        assert_eq!(
            ChatFormat::Qwen3.prompt_with(None, "Hi", true),
            "<|im_start|>user\nHi<|im_end|>\n<|im_start|>assistant\n"
        );
        assert_eq!(
            ChatFormat::Qwen3.continuation_with("Next", false),
            "<|im_start|>user\nNext<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"
        );
        assert_eq!(
            ChatFormat::Qwen3.continuation_with("Next", true),
            "<|im_start|>user\nNext<|im_end|>\n<|im_start|>assistant\n"
        );
        assert_eq!(
            ChatFormat::Qwen3.prompt(None, "Hi"),
            "<|im_start|>user\nHi<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"
        );
    }

    #[test]
    fn wraps_a_smollm2_conversation() {
        assert_eq!(
            ChatFormat::SmolLm2.prompt(None, "Hi"),
            "<|im_start|>system\nYou are a helpful AI assistant named SmolLM, trained by Hugging Face<|im_end|>\n<|im_start|>user\nHi<|im_end|>\n<|im_start|>assistant\n"
        );
        assert_eq!(
            ChatFormat::SmolLm2.prompt(Some("Be brief"), "Hi"),
            "<|im_start|>system\nBe brief<|im_end|>\n<|im_start|>user\nHi<|im_end|>\n<|im_start|>assistant\n"
        );
        assert_eq!(
            ChatFormat::SmolLm2.continuation("Next"),
            "<|im_start|>user\nNext<|im_end|>\n<|im_start|>assistant\n"
        );
        assert_eq!(
            ChatFormat::SmolLm2.turn(Role::Assistant, "Hello"),
            "<|im_start|>assistant\nHello<|im_end|>\n"
        );
        assert_eq!(
            ChatFormat::SmolLm2.transcript(
                None,
                &[(Role::User, "First"), (Role::Assistant, "One")],
                "Second"
            ),
            "<|im_start|>system\nYou are a helpful AI assistant named SmolLM, trained by Hugging Face<|im_end|>\n<|im_start|>user\nFirst<|im_end|>\n<|im_start|>assistant\nOne<|im_end|>\n<|im_start|>user\nSecond<|im_end|>\n<|im_start|>assistant\n"
        );
        assert_eq!(ChatFormat::SmolLm2.bos(), "");
        assert_eq!(ChatFormat::SmolLm2.turn_end(), "<|im_end|>\n");
        assert!(!ChatFormat::SmolLm2.supports_thinking());
        assert_eq!(ChatFormat::SmolLm2.stop_markers()[0], "<|im_end|>");
    }

    #[test]
    fn wraps_a_deepseek_conversation() {
        assert_eq!(
            ChatFormat::DeepSeek.prompt(None, "Hi"),
            "<｜begin▁of▁sentence｜><｜User｜>Hi<｜Assistant｜>"
        );
        assert_eq!(
            ChatFormat::DeepSeek.prompt(Some("Be brief"), "Hi"),
            "<｜begin▁of▁sentence｜>Be brief<｜User｜>Hi<｜Assistant｜>"
        );
        assert_eq!(
            ChatFormat::DeepSeek.continuation("Next"),
            "<｜User｜>Next<｜Assistant｜>"
        );
        assert_eq!(
            ChatFormat::DeepSeek.turn(Role::Assistant, "Hello"),
            "<｜Assistant｜>Hello<｜end▁of▁sentence｜>"
        );
        assert_eq!(
            ChatFormat::DeepSeek.turn(Role::Assistant, "reasoning</think>answer"),
            "<｜Assistant｜>answer<｜end▁of▁sentence｜>"
        );
        assert_eq!(
            ChatFormat::DeepSeek.turn(Role::User, "Question"),
            "<｜User｜>Question"
        );
        assert_eq!(ChatFormat::DeepSeek.turn(Role::System, "Rules"), "Rules");
        assert_eq!(
            ChatFormat::DeepSeek.transcript(
                Some("Rules"),
                &[(Role::User, "First"), (Role::Assistant, "One")],
                "Second"
            ),
            "<｜begin▁of▁sentence｜>Rules<｜User｜>First<｜Assistant｜>One<｜end▁of▁sentence｜><｜User｜>Second<｜Assistant｜>"
        );
        assert_eq!(ChatFormat::DeepSeek.bos(), DEEPSEEK_BOS);
        assert_eq!(ChatFormat::DeepSeek.turn_end(), DEEPSEEK_EOS);
        assert!(!ChatFormat::DeepSeek.supports_thinking());
        assert_eq!(ChatFormat::DeepSeek.stop_markers()[0], DEEPSEEK_EOS);
    }

    #[test]
    fn detects_chat_formats_from_gguf_templates() {
        let cases = [
            (
                "<|im_start|>user\n{{ content }}<|im_end|>",
                Architecture::Qwen2,
                ChatFormat::ChatMl,
            ),
            (
                "<|im_start|>user\n{{ content }}<|im_end|> enable_thinking",
                Architecture::Qwen3,
                ChatFormat::Qwen3,
            ),
            (
                "<|start_header_id|>{{ role }}<|end_header_id|>",
                Architecture::Llama,
                ChatFormat::Llama3,
            ),
            (
                "<start_of_turn>user\n{{ content }}<end_of_turn>",
                Architecture::Gemma3,
                ChatFormat::Gemma3,
            ),
            (
                "[INST] {{ content }} [/INST]",
                Architecture::Llama,
                ChatFormat::Mistral,
            ),
            (
                "<|im_start|>system<|im_sep|>{{ content }}<|im_end|>",
                Architecture::Phi3,
                ChatFormat::Phi4,
            ),
            (
                "You are a helpful AI assistant named SmolLM, trained by Hugging Face<|im_end|>",
                Architecture::Llama,
                ChatFormat::SmolLm2,
            ),
            (
                "{{ bos_token }}{% for message in messages %}{% if message['role'] == 'user' %}{{ '<｜User｜>' + message['content'] }}{% else %}{{ '<｜Assistant｜>' + message['content'] + '<｜end▁of▁sentence｜>' }}{% endif %}{% endfor %}",
                Architecture::Qwen2,
                ChatFormat::DeepSeek,
            ),
        ];
        for (template, architecture, expected) in cases {
            assert_eq!(
                ChatFormat::from_template(template, architecture),
                Some(expected)
            );
        }
        assert_eq!(
            ChatFormat::from_template("{{ messages }}", Architecture::Llama),
            None
        );
    }

    #[test]
    fn wraps_a_phi4_conversation() {
        assert_eq!(
            ChatFormat::Phi4.prompt(None, "Hi"),
            "<|im_start|>user<|im_sep|>Hi<|im_end|><|im_start|>assistant<|im_sep|>"
        );
        assert_eq!(
            ChatFormat::Phi4.prompt(Some("Be brief"), "Hi"),
            "<|im_start|>system<|im_sep|>Be brief<|im_end|><|im_start|>user<|im_sep|>Hi<|im_end|><|im_start|>assistant<|im_sep|>"
        );
        assert_eq!(
            ChatFormat::Phi4.continuation("Next"),
            "<|im_start|>user<|im_sep|>Next<|im_end|><|im_start|>assistant<|im_sep|>"
        );
        assert_eq!(
            ChatFormat::Phi4.turn(Role::Assistant, "Hello"),
            "<|im_start|>assistant<|im_sep|>Hello<|im_end|>"
        );
        assert_eq!(ChatFormat::Phi4.turn_end(), "<|im_end|>");
        assert!(!ChatFormat::Phi4.supports_thinking());
    }

    #[test]
    fn maps_supported_architectures() {
        assert_eq!(
            ChatFormat::for_architecture(Architecture::Qwen2),
            ChatFormat::ChatMl
        );
        assert_eq!(
            ChatFormat::for_architecture(Architecture::Qwen3),
            ChatFormat::Qwen3
        );
        assert_eq!(
            ChatFormat::for_architecture(Architecture::Llama),
            ChatFormat::Llama3
        );
        assert_eq!(
            ChatFormat::for_architecture(Architecture::Gemma3),
            ChatFormat::Gemma3
        );
        assert_eq!(
            ChatFormat::for_architecture(Architecture::Phi3),
            ChatFormat::Phi4
        );
        assert!(ChatFormat::Qwen3.supports_thinking());
        assert!(!ChatFormat::ChatMl.supports_thinking());
        assert!(!ChatFormat::Llama3.supports_thinking());
        assert!(!ChatFormat::Gemma3.supports_thinking());
        assert!(!ChatFormat::Mistral.supports_thinking());
        assert!(!ChatFormat::SmolLm2.supports_thinking());
        assert!(!ChatFormat::DeepSeek.supports_thinking());
        assert_eq!(ChatFormat::ChatMl.stop_markers()[0], "<|im_end|>");
        assert_eq!(ChatFormat::Qwen3.stop_markers()[0], "<|im_end|>");
        assert_eq!(ChatFormat::Llama3.stop_markers()[0], "<|eot_id|>");
        assert_eq!(ChatFormat::Gemma3.stop_markers()[0], "<end_of_turn>");
        assert_eq!(ChatFormat::SmolLm2.stop_markers()[0], "<|im_end|>");
        assert_eq!(ChatFormat::DeepSeek.stop_markers()[0], DEEPSEEK_EOS);
    }

    #[test]
    fn sampling_profiles_are_valid_for_every_chat_format() {
        let formats = [
            ChatFormat::ChatMl,
            ChatFormat::Qwen3,
            ChatFormat::Llama3,
            ChatFormat::Gemma3,
            ChatFormat::Mistral,
            ChatFormat::Phi4,
            ChatFormat::SmolLm2,
            ChatFormat::DeepSeek,
        ];
        for format in formats {
            for thinking in [false, true] {
                let profile = format.sampling_profile(thinking, Some("0.5B"));
                assert_eq!(profile.seed, 42);
                assert!(profile.sampler().is_ok(), "format {format:?}");
            }
        }
        assert_eq!(
            ChatFormat::Qwen3.sampling_profile(false, None).temperature,
            0.7
        );
        assert_eq!(
            ChatFormat::Qwen3.sampling_profile(true, None).temperature,
            0.6
        );
        assert_eq!(
            ChatFormat::ChatMl
                .sampling_profile(false, Some("0.5B"))
                .repeat_penalty,
            1.05
        );
        assert_eq!(
            ChatFormat::ChatMl
                .sampling_profile(false, Some("7B"))
                .repeat_penalty,
            1.1
        );
        assert_eq!(
            SamplingProfile::bench(),
            SamplingProfile::new(0.0, 1.0, None, 42, 1.0, 96)
        );
        assert!(SamplingProfile::bench().sampler().is_ok());
        assert_eq!(
            ChatFormat::Qwen3.thinking_mode(),
            ThinkingMode::Optional
        );
        assert_eq!(
            ChatFormat::DeepSeek.thinking_mode(),
            ThinkingMode::Always
        );
        assert_eq!(ChatFormat::ChatMl.thinking_mode(), ThinkingMode::None);
    }

    #[test]
    fn reports_unknown_chat_architecture_with_supported_list() {
        let error = ChatError::UnsupportedArchitecture(String::from("granite")).to_string();
        assert_eq!(
            error,
            "chat format for architecture granite is not supported\nsupported architectures:\n  qwen2\n  qwen3\n  llama\n  gemma3\n  phi3"
        );
    }

    #[test]
    fn formats_bos_prefixes_for_every_chat_format() {
        let formats = [
            (ChatFormat::ChatMl, ""),
            (ChatFormat::Qwen3, ""),
            (ChatFormat::Llama3, "<|begin_of_text|>"),
            (ChatFormat::Gemma3, "<bos>"),
            (ChatFormat::Mistral, "<s>"),
            (ChatFormat::Phi4, ""),
            (ChatFormat::SmolLm2, ""),
            (ChatFormat::DeepSeek, DEEPSEEK_BOS),
        ];
        for (format, bos) in formats {
            assert_eq!(format.bos(), bos);
            let prompt = format.prompt(None, "Hi");
            assert!(prompt.starts_with(bos), "format {format:?}");
            assert!(prompt.len() > bos.len(), "format {format:?}");
        }
    }
}
