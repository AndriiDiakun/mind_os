mod bpe;
mod bytes;
mod lookup;
mod nfc;
mod nfc_tables;
mod pre;
mod special;
mod spm;
mod stream;
mod tables;
mod unicode;

pub use stream::StreamDecoder;
pub use tables::UNICODE_VERSION;

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use crate::gguf::{Gguf, MetaValue};
use crate::source::TensorSource;

const TOKENS_KEY: &str = "tokenizer.ggml.tokens";
const TYPES_KEY: &str = "tokenizer.ggml.token_type";
const SCORES_KEY: &str = "tokenizer.ggml.scores";
const MERGES_KEY: &str = "tokenizer.ggml.merges";
const MODEL_KEY: &str = "tokenizer.ggml.model";
const PRE_KEY: &str = "tokenizer.ggml.pre";
const BOS_KEY: &str = "tokenizer.ggml.bos_token_id";
const EOS_KEY: &str = "tokenizer.ggml.eos_token_id";
const PADDING_KEY: &str = "tokenizer.ggml.padding_token_id";

const TOKEN_TYPE_UNKNOWN: i32 = 2;
const TOKEN_TYPE_CONTROL: i32 = 3;
const TOKEN_TYPE_USER_DEFINED: i32 = 4;
const TOKEN_TYPE_BYTE: i32 = 6;

const MODEL_GPT2: &str = "gpt2";
const MODEL_LLAMA: &str = "llama";
const PRE_DEFAULT: &str = "default";
const SUPPORTED_TOKENIZERS: &[(&str, &str)] = &[
    (MODEL_GPT2, "qwen2"),
    (MODEL_GPT2, "deepseek-r1-qwen"),
    (MODEL_GPT2, "llama-bpe"),
    (MODEL_GPT2, "dbrx"),
    (MODEL_GPT2, "smollm"),
    (MODEL_GPT2, "tekken"),
    (MODEL_LLAMA, PRE_DEFAULT),
];

#[derive(Debug)]
pub enum TokenizerError {
    Gguf(crate::gguf::GgufError),
    MissingMetadata(&'static str),
    UnsupportedTokenizer { model: String, pre: String },
    LengthMismatch { tokens: usize, types: usize },
    ScoresMismatch { tokens: usize, scores: usize },
    TooManyTokens(usize),
    BadSpecialToken(&'static str),
    EmptySpecialToken,
    BadScore(u32),
    MissingByteToken(u8),
    BadMerge(String),
    MissingMergeResult(String),
}

impl From<crate::gguf::GgufError> for TokenizerError {
    fn from(error: crate::gguf::GgufError) -> Self {
        Self::Gguf(error)
    }
}

impl fmt::Display for TokenizerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gguf(error) => write!(f, "{error}"),
            Self::MissingMetadata(key) => write!(f, "metadata {key} is missing"),
            Self::UnsupportedTokenizer { model, pre } => {
                write!(f, "tokenizer {model}/{pre} is not supported\nsupported tokenizers:")?;
                for (supported_model, supported_pre) in SUPPORTED_TOKENIZERS {
                    write!(f, "\n  {supported_model}/{supported_pre}")?;
                }
                Ok(())
            }
            Self::LengthMismatch { tokens, types } => write!(
                f,
                "token table has {tokens} entries but the type table has {types}"
            ),
            Self::ScoresMismatch { tokens, scores } => write!(
                f,
                "token table has {tokens} entries but the score table has {scores}"
            ),
            Self::TooManyTokens(count) => write!(f, "token table has too many entries: {count}"),
            Self::BadSpecialToken(key) => write!(f, "metadata {key} is outside the vocabulary"),
            Self::EmptySpecialToken => write!(f, "special token text is empty"),
            Self::BadScore(id) => write!(f, "token {id} has an invalid score"),
            Self::MissingByteToken(byte) => write!(f, "vocabulary has no symbol for byte {byte}"),
            Self::BadMerge(line) => write!(f, "malformed merge {line:?}"),
            Self::MissingMergeResult(piece) => {
                write!(f, "merge result {piece:?} is not in vocabulary")
            }
        }
    }
}

enum Backend {
    Bpe {
        pre: pre::PreTokenizer,
        merges: bpe::MergeTable,
        ignore_merges: bool,
        sorted: Option<Vec<u32>>,
    },
    Spm(Box<spm::Spm>),
}

enum TokenizerKind {
    Bpe(pre::PreTokenizer),
    Spm,
}

pub struct Tokenizer {
    tokens: Vec<String>,
    special_flags: Vec<bool>,
    specials: Vec<special::SpecialToken>,
    eos_token_id: Option<u32>,
    backend: Backend,
    byte_ids: [Option<u32>; 256],
    byte_chars: [u32; 256],
}

impl Tokenizer {
    pub fn check_gguf<S: TensorSource>(gguf: &Gguf<S>) -> Result<(), TokenizerError> {
        Self::kind(gguf).map(|_| ())
    }

    fn kind<S: TensorSource>(gguf: &Gguf<S>) -> Result<TokenizerKind, TokenizerError> {
        let model = require_str(gguf, MODEL_KEY)?;
        let name = require_str(gguf, PRE_KEY)?;
        if model == MODEL_LLAMA && name == PRE_DEFAULT {
            return Ok(TokenizerKind::Spm);
        }
        if model == MODEL_GPT2 {
            if let Some(pre) = pre::PreTokenizer::from_name(name) {
                return Ok(TokenizerKind::Bpe(pre));
            }
        }
        Err(TokenizerError::UnsupportedTokenizer {
            model: String::from(model),
            pre: String::from(name),
        })
    }

    pub fn from_gguf<S: TensorSource>(gguf: &Gguf<S>) -> Result<Self, TokenizerError> {
        let kind = Self::kind(gguf)?;
        let tokens = gguf.string_array(require(gguf, TOKENS_KEY)?)?;
        let types = gguf.int32_array(require(gguf, TYPES_KEY)?)?;
        if tokens.len() != types.len() {
            return Err(TokenizerError::LengthMismatch {
                tokens: tokens.len(),
                types: types.len(),
            });
        }
        if tokens.len() > u32::MAX as usize {
            return Err(TokenizerError::TooManyTokens(tokens.len()));
        }
        let mut eos_token_id = None;
        for key in [BOS_KEY, EOS_KEY, PADDING_KEY] {
            if let Some(value) = gguf.find_u64(key) {
                if value >= tokens.len() as u64 {
                    return Err(TokenizerError::BadSpecialToken(key));
                }
                if key == EOS_KEY {
                    eos_token_id = Some(value as u32);
                }
            }
        }

        let byte_chars = bytes::byte_chars();
        let mut byte_ids = [None; 256];
        let mut special_flags = vec![false; tokens.len()];

        let backend = match kind {
            TokenizerKind::Bpe(pre) => {
                let merge_lines = gguf.string_array(require(gguf, MERGES_KEY)?)?;
                let index: BTreeMap<&str, u32> = tokens
                    .iter()
                    .enumerate()
                    .map(|(id, token)| (token.as_str(), id as u32))
                    .collect();

                for byte in 0..256usize {
                    let symbol = char::from_u32(byte_chars[byte])
                        .ok_or(TokenizerError::MissingByteToken(byte as u8))?;
                    let mut buffer = [0u8; 4];
                    let text = symbol.encode_utf8(&mut buffer);
                    byte_ids[byte] = index.get(text).copied();
                }

                let mut entries = Vec::with_capacity(merge_lines.len());
                for (rank, line) in merge_lines.iter().enumerate() {
                    let (left, right) = line
                        .split_once(' ')
                        .ok_or_else(|| TokenizerError::BadMerge(line.clone()))?;
                    let left_id = *index
                        .get(left)
                        .ok_or_else(|| TokenizerError::BadMerge(line.clone()))?;
                    let right_id = *index
                        .get(right)
                        .ok_or_else(|| TokenizerError::BadMerge(line.clone()))?;
                    let mut merged = String::with_capacity(left.len() + right.len());
                    merged.push_str(left);
                    merged.push_str(right);
                    let result = *index
                        .get(merged.as_str())
                        .ok_or_else(|| TokenizerError::MissingMergeResult(merged.clone()))?;
                    entries.push(bpe::MergeEntry {
                        key: bpe::merge_key(left_id, right_id),
                        rank: rank as u32,
                        result,
                    });
                }

                let ignore_merges = pre == pre::PreTokenizer::Tekken;
                let sorted = ignore_merges.then(|| lookup::sorted_ids(&tokens));
                Backend::Bpe {
                    pre,
                    merges: bpe::MergeTable::new(entries),
                    ignore_merges,
                    sorted,
                }
            }
            TokenizerKind::Spm => {
                let scores = gguf.f32_array(require(gguf, SCORES_KEY)?)?;
                if tokens.len() != scores.len() {
                    return Err(TokenizerError::ScoresMismatch {
                        tokens: tokens.len(),
                        scores: scores.len(),
                    });
                }
                for (id, &score) in scores.iter().enumerate() {
                    if !score.is_finite() {
                        return Err(TokenizerError::BadScore(id as u32));
                    }
                }
                let sorted = lookup::sorted_ids(&tokens);

                let mut spm_bytes = [None; 256];
                for (id, token) in tokens.iter().enumerate() {
                    if types[id] != TOKEN_TYPE_BYTE {
                        continue;
                    }
                    if let Some(value) = parse_byte_token(token) {
                        if spm_bytes[value as usize].is_none() {
                            spm_bytes[value as usize] = Some(id as u32);
                        }
                    }
                }
                for (byte, present) in spm_bytes.iter().enumerate() {
                    if present.is_none() {
                        return Err(TokenizerError::MissingByteToken(byte as u8));
                    }
                }
                byte_ids = spm_bytes;
                let byte_tokens = spm_bytes
                    .iter()
                    .enumerate()
                    .filter_map(|(byte, id)| id.map(|id| (id, byte as u8)))
                    .collect();
                Backend::Spm(Box::new(spm::Spm::new(
                    scores,
                    sorted,
                    spm_bytes.map(|value| value.unwrap_or(0)),
                    byte_tokens,
                )))
            }
        };
        let specials = special::collect(
            &tokens,
            &types,
            matches!(&backend, Backend::Spm(_)),
            &mut special_flags,
        )?;

        Ok(Self {
            tokens,
            special_flags,
            specials,
            eos_token_id,
            backend,
            byte_ids,
            byte_chars,
        })
    }

    pub fn token_count(&self) -> usize {
        self.tokens.len()
    }

    pub fn merge_count(&self) -> usize {
        match &self.backend {
            Backend::Bpe { merges, .. } => merges.len(),
            Backend::Spm(_) => 0,
        }
    }

    pub fn special_count(&self) -> usize {
        self.specials.len()
    }

    pub fn token(&self, id: u32) -> Option<&str> {
        self.tokens.get(id as usize).map(String::as_str)
    }

    pub fn eos_token_id(&self) -> Option<u32> {
        self.eos_token_id
    }

    pub fn token_id(&self, text: &str) -> Option<u32> {
        if let Some(special) = self.specials.iter().find(|special| special.text == text) {
            return Some(special.id);
        }
        match self.encode_to_vec(text).as_slice() {
            [id] => Some(*id),
            _ => None,
        }
    }

    pub fn is_special(&self, id: u32) -> bool {
        self.special_flags
            .get(id as usize)
            .copied()
            .unwrap_or(false)
    }

    pub fn encode(&self, text: &str, out: &mut Vec<u32>) {
        let strip = matches!(
            &self.backend,
            Backend::Bpe { pre, .. } if pre.strips_special_whitespace()
        );
        special::encode(&self.specials, strip, text, out, |plain, out| {
            self.encode_plain(plain, out);
        });
    }

    pub fn encode_to_vec(&self, text: &str) -> Vec<u32> {
        let mut out = Vec::new();
        self.encode(text, &mut out);
        out
    }

    pub fn decode(&self, ids: &[u32]) -> String {
        let mut bytes = Vec::new();
        for &id in ids {
            self.token_bytes(id, &mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    pub fn stream(&self) -> StreamDecoder<'_> {
        StreamDecoder::new(self)
    }

    fn token_bytes(&self, id: u32, out: &mut Vec<u8>) {
        let Some(piece) = self.tokens.get(id as usize) else {
            return;
        };
        if self.is_special(id) {
            out.extend_from_slice(piece.as_bytes());
            return;
        }
        match &self.backend {
            Backend::Bpe { .. } => {
                for symbol in piece.chars() {
                    if let Some(byte) = self.byte_of(symbol) {
                        out.push(byte);
                    }
                }
            }
            Backend::Spm(spm) => {
                if let Some(byte) = spm.byte_for_id(id) {
                    out.push(byte);
                    return;
                }
                for symbol in piece.chars() {
                    if symbol == '\u{2581}' {
                        out.push(b' ');
                    } else {
                        let mut buffer = [0u8; 4];
                        out.extend_from_slice(symbol.encode_utf8(&mut buffer).as_bytes());
                    }
                }
            }
        }
    }

    fn byte_of(&self, symbol: char) -> Option<u8> {
        let code = symbol as u32;
        self.byte_chars
            .iter()
            .position(|&candidate| candidate == code)
            .map(|index| index as u8)
    }

    fn encode_plain(&self, text: &str, out: &mut Vec<u32>) {
        match &self.backend {
            Backend::Bpe {
                pre,
                merges,
                ignore_merges,
                sorted,
            } => {
                let normalized = if pre.normalizes_nfc() {
                    Some(nfc::normalize(text))
                } else {
                    None
                };
                let text = normalized.as_deref().unwrap_or(text);
                if text.is_empty() {
                    return;
                }
                let chars: Vec<char> = text.chars().collect();
                let mut symbols = Vec::new();
                let mut encoded = String::new();
                let mut buffer = [0u8; 4];
                for (start, end) in pre::split(&chars, *pre) {
                    symbols.clear();
                    encoded.clear();
                    for &symbol in &chars[start..end] {
                        for &byte in symbol.encode_utf8(&mut buffer).as_bytes() {
                            if let Some(id) = self.byte_ids[byte as usize] {
                                symbols.push(id);
                                if *ignore_merges {
                                    if let Some(ch) =
                                        char::from_u32(self.byte_chars[byte as usize])
                                    {
                                        encoded.push(ch);
                                    }
                                }
                            }
                        }
                    }
                    if *ignore_merges {
                        if let Some(sorted) = sorted.as_deref() {
                            if let Some(id) = lookup::find(&self.tokens, sorted, &encoded) {
                                out.push(id);
                                continue;
                            }
                        }
                    }
                    bpe::merge(&symbols, merges, out);
                }
            }
            Backend::Spm(spm) => {
                spm.encode(&self.tokens, text, out);
            }
        }
    }
}

fn parse_byte_token(token: &str) -> Option<u8> {
    let bytes = token.as_bytes();
    if bytes.len() != 6 || &bytes[..3] != b"<0x" || bytes[5] != b'>' {
        return None;
    }
    let high = hex_nibble(bytes[3])?;
    let low = hex_nibble(bytes[4])?;
    Some((high << 4) | low)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn require<'a, S: TensorSource>(
    gguf: &'a Gguf<S>,
    key: &'static str,
) -> Result<&'a MetaValue, TokenizerError> {
    gguf.find(key).ok_or(TokenizerError::MissingMetadata(key))
}

fn require_str<'a, S: TensorSource>(
    gguf: &'a Gguf<S>,
    key: &'static str,
) -> Result<&'a str, TokenizerError> {
    gguf.find_str(key)
        .ok_or(TokenizerError::MissingMetadata(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAGIC: u32 = 0x4655_4747;

    fn push_string(out: &mut Vec<u8>, text: &str) {
        out.extend_from_slice(&(text.len() as u64).to_le_bytes());
        out.extend_from_slice(text.as_bytes());
    }

    fn push_string_kv(out: &mut Vec<u8>, key: &str, value: &str) {
        push_string(out, key);
        out.extend_from_slice(&8u32.to_le_bytes());
        push_string(out, value);
    }

    fn push_string_array(out: &mut Vec<u8>, key: &str, values: &[String]) {
        push_string(out, key);
        out.extend_from_slice(&9u32.to_le_bytes());
        out.extend_from_slice(&8u32.to_le_bytes());
        out.extend_from_slice(&(values.len() as u64).to_le_bytes());
        for value in values {
            push_string(out, value);
        }
    }

    fn push_i32_array(out: &mut Vec<u8>, key: &str, values: &[i32]) {
        push_string(out, key);
        out.extend_from_slice(&9u32.to_le_bytes());
        out.extend_from_slice(&5u32.to_le_bytes());
        out.extend_from_slice(&(values.len() as u64).to_le_bytes());
        for value in values {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }

    fn push_f32_array(out: &mut Vec<u8>, key: &str, values: &[f32]) {
        push_string(out, key);
        out.extend_from_slice(&9u32.to_le_bytes());
        out.extend_from_slice(&6u32.to_le_bytes());
        out.extend_from_slice(&(values.len() as u64).to_le_bytes());
        for value in values {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }

    fn spm_vocab() -> (Vec<String>, Vec<i32>, Vec<f32>) {
        let mut tokens = Vec::new();
        let mut types = Vec::new();
        let mut scores = Vec::new();
        for (token, kind) in [("<unk>", 2), ("<bos>", 3), ("<end_of_turn>", 3)] {
            tokens.push(String::from(token));
            types.push(kind);
            scores.push(0.0);
        }
        for byte in 0..256u16 {
            tokens.push(alloc::format!("<0x{byte:02X}>"));
            types.push(6);
            scores.push(0.0);
        }
        for (token, score) in [
            ("▁", -2.0),
            ("a", -3.0),
            ("b", -3.0),
            ("ab", -1.0),
        ] {
            tokens.push(String::from(token));
            types.push(1);
            scores.push(score);
        }
        (tokens, types, scores)
    }

    fn tokenizer_bytes_with_special(
        model: &str,
        pre: &str,
        tokens: &[String],
        types: &[i32],
        scores: &[f32],
        special: Option<(&str, u32)>,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC.to_le_bytes());
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&(5u64 + u64::from(special.is_some())).to_le_bytes());
        push_string_kv(&mut out, MODEL_KEY, model);
        push_string_kv(&mut out, PRE_KEY, pre);
        push_string_array(&mut out, TOKENS_KEY, tokens);
        push_i32_array(&mut out, TYPES_KEY, types);
        push_f32_array(&mut out, SCORES_KEY, scores);
        if let Some((key, value)) = special {
            push_string(&mut out, key);
            out.extend_from_slice(&4u32.to_le_bytes());
            out.extend_from_slice(&value.to_le_bytes());
        }
        while out.len() % 32 != 0 {
            out.push(0);
        }
        out
    }

    fn tokenizer_bytes(
        model: &str,
        pre: &str,
        tokens: &[String],
        types: &[i32],
        scores: &[f32],
    ) -> Vec<u8> {
        tokenizer_bytes_with_special(model, pre, tokens, types, scores, None)
    }

    fn tokenizer(tokens: &[String], types: &[i32], scores: &[f32]) -> Result<Tokenizer, TokenizerError> {
        let bytes = tokenizer_bytes("llama", "default", tokens, types, scores);
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        Tokenizer::from_gguf(&gguf)
    }

    fn bpe_tokenizer_bytes_with_special(
        model: &str,
        pre: &str,
        tokens: &[String],
        types: &[i32],
        merges: &[String],
        special: Option<(&str, u32)>,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC.to_le_bytes());
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&(5u64 + u64::from(special.is_some())).to_le_bytes());
        push_string_kv(&mut out, MODEL_KEY, model);
        push_string_kv(&mut out, PRE_KEY, pre);
        push_string_array(&mut out, TOKENS_KEY, tokens);
        push_i32_array(&mut out, TYPES_KEY, types);
        push_string_array(&mut out, MERGES_KEY, merges);
        if let Some((key, value)) = special {
            push_string(&mut out, key);
            out.extend_from_slice(&4u32.to_le_bytes());
            out.extend_from_slice(&value.to_le_bytes());
        }
        while out.len() % 32 != 0 {
            out.push(0);
        }
        out
    }

    fn bpe_tokenizer_bytes(
        model: &str,
        pre: &str,
        tokens: &[String],
        types: &[i32],
        merges: &[String],
    ) -> Vec<u8> {
        bpe_tokenizer_bytes_with_special(model, pre, tokens, types, merges, None)
    }

    #[test]
    fn tekken_bpe_prefers_whole_tokens_and_keeps_specials() {
        let byte_chars = bytes::byte_chars();
        let mut tokens = Vec::new();
        let mut types = Vec::new();
        tokens.push(String::from("<s>"));
        types.push(TOKEN_TYPE_CONTROL);
        tokens.push(String::from("<unk>"));
        types.push(TOKEN_TYPE_CONTROL);
        for &code in &byte_chars {
            let ch = char::from_u32(code).expect("byte char");
            let mut buffer = [0u8; 4];
            tokens.push(String::from(ch.encode_utf8(&mut buffer)));
            types.push(1);
        }
        let hello = tokens.len() as u32;
        tokens.push(String::from("hello"));
        types.push(1);
        let space_hello = tokens.len() as u32;
        tokens.push(String::from("Ġhello"));
        types.push(1);
        let bytes = bpe_tokenizer_bytes("gpt2", "tekken", &tokens, &types, &[]);
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        let tokenizer = Tokenizer::from_gguf(&gguf).expect("tokenizer");
        assert_eq!(tokenizer.encode_to_vec("hello"), [hello]);
        assert_eq!(tokenizer.encode_to_vec(" hello"), [space_hello]);
        assert_eq!(
            tokenizer.encode_to_vec("<s>hello"),
            [0, hello]
        );
        let x = tokenizer.encode_to_vec("x");
        assert_eq!(x.len(), 1);
        assert_ne!(x[0], hello);
        assert_eq!(tokenizer.decode(&[hello]), "hello");
        assert_eq!(tokenizer.decode(&[space_hello]), " hello");
        assert_eq!(tokenizer.decode(&[0]), "<s>");
        let bad = bpe_tokenizer_bytes("gpt2", "unknown", &tokens, &types, &[]);
        let gguf = Gguf::open(bad.as_slice()).expect("parse");
        assert!(matches!(
            Tokenizer::check_gguf(&gguf),
            Err(TokenizerError::UnsupportedTokenizer { .. })
        ));
    }

    fn gpt2_byte_vocab() -> (Vec<String>, Vec<i32>) {
        let byte_chars = bytes::byte_chars();
        let mut tokens = Vec::with_capacity(256);
        let mut types = Vec::with_capacity(256);
        for &code in &byte_chars {
            let ch = char::from_u32(code).expect("byte char");
            let mut buffer = [0u8; 4];
            tokens.push(String::from(ch.encode_utf8(&mut buffer)));
            types.push(1);
        }
        (tokens, types)
    }

    #[test]
    fn dbrx_matches_hf_normalization_and_special_stripping() {
        let (mut tokens, mut types) = gpt2_byte_vocab();
        let end = tokens.len() as u32;
        tokens.push(String::from("<|im_end|>"));
        types.push(TOKEN_TYPE_CONTROL);
        let start = tokens.len() as u32;
        tokens.push(String::from("<|im_start|>"));
        types.push(TOKEN_TYPE_CONTROL);

        let dbrx_bytes = bpe_tokenizer_bytes("gpt2", "dbrx", &tokens, &types, &[]);
        let dbrx_gguf = Gguf::open(dbrx_bytes.as_slice()).expect("parse");
        let dbrx = Tokenizer::from_gguf(&dbrx_gguf).expect("dbrx tokenizer");
        assert_eq!(dbrx.encode_to_vec("e\u{301}"), [101, 204, 129]);
        assert_eq!(dbrx.encode_to_vec("a \t<|im_end|>\n b"), [97, end, 98]);
        assert_eq!(
            dbrx.encode_to_vec(" <|im_start|> <|im_end|> "),
            [start, end]
        );

        let qwen_bytes = bpe_tokenizer_bytes("gpt2", "qwen2", &tokens, &types, &[]);
        let qwen_gguf = Gguf::open(qwen_bytes.as_slice()).expect("parse");
        let qwen = Tokenizer::from_gguf(&qwen_gguf).expect("qwen tokenizer");
        assert_eq!(qwen.encode_to_vec("e\u{301}"), [195, 169]);
        assert_eq!(qwen.encode_to_vec("a <|im_end|>"), [97, 32, end]);
    }

    #[test]
    fn chat_stops_include_eos_token_from_metadata() {
        let (mut tokens, mut types) = gpt2_byte_vocab();
        let end = tokens.len() as u32;
        tokens.push(String::from("<|im_end|>"));
        types.push(TOKEN_TYPE_CONTROL);
        let custom_eos = tokens.len() as u32;
        tokens.push(String::from("<|custom_eos|>"));
        types.push(TOKEN_TYPE_CONTROL);
        let bytes = bpe_tokenizer_bytes_with_special(
            "gpt2",
            "qwen2",
            &tokens,
            &types,
            &[],
            Some((EOS_KEY, custom_eos)),
        );
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        let tokenizer = Tokenizer::from_gguf(&gguf).expect("tokenizer");
        assert_eq!(tokenizer.eos_token_id(), Some(custom_eos));
        let stops = crate::chat::ChatFormat::Qwen3
            .stop_ids(&tokenizer)
            .expect("stops");
        assert_eq!(stops, [end, custom_eos]);
    }

    #[test]
    fn smollm_bpe_skips_missing_byte_symbols() {
        let (mut tokens, mut types) = gpt2_byte_vocab();
        tokens.remove(4);
        types.remove(4);
        let bytes = bpe_tokenizer_bytes("gpt2", "smollm", &tokens, &types, &[]);
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        let tokenizer = Tokenizer::from_gguf(&gguf).expect("tokenizer");
        assert_eq!(tokenizer.encode_to_vec("a\u{4}b"), [96, 97]);
    }

    #[test]
    fn rejects_empty_special_tokens() {
        let (mut tokens, mut types) = gpt2_byte_vocab();
        tokens.push(String::new());
        types.push(TOKEN_TYPE_CONTROL);
        let bytes = bpe_tokenizer_bytes("gpt2", "qwen2", &tokens, &types, &[]);
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        assert!(matches!(
            Tokenizer::from_gguf(&gguf).err(),
            Some(TokenizerError::EmptySpecialToken)
        ));
        let (mut tokens, mut types, mut scores) = spm_vocab();
        tokens.push(String::new());
        types.push(TOKEN_TYPE_CONTROL);
        scores.push(0.0);
        assert!(matches!(
            tokenizer(&tokens, &types, &scores).err(),
            Some(TokenizerError::EmptySpecialToken)
        ));
    }

    fn id_of(tokens: &[String], name: &str) -> u32 {
        tokens
            .iter()
            .position(|token| token == name)
            .expect("token") as u32
    }

    #[test]
    fn spm_tokenizes_merges_specials_and_bytes() {
        let (tokens, types, scores) = spm_vocab();
        let tokenizer = tokenizer(&tokens, &types, &scores).expect("tokenizer");
        let ab = id_of(&tokens, "ab");
        let a = id_of(&tokens, "a");
        let end = id_of(&tokens, "<end_of_turn>");
        assert_eq!(tokenizer.token_count(), tokens.len());
        assert_eq!(tokenizer.merge_count(), 0);
        assert_eq!(tokenizer.special_count(), 3);
        assert_eq!(
            tokenizer.encode_to_vec("ab<end_of_turn>a"),
            [ab, end, a]
        );
        assert_eq!(
            tokenizer.encode_to_vec("é"),
            [
                id_of(&tokens, "<0xC3>"),
                id_of(&tokens, "<0xA9>")
            ]
        );
        assert_eq!(tokenizer.decode(&[ab]), "ab");
        assert_eq!(
            tokenizer.decode(&[
                id_of(&tokens, "▁"),
                id_of(&tokens, "<0xC3>"),
                id_of(&tokens, "<0xA9>")
            ]),
            " é"
        );
        assert_eq!(tokenizer.decode(&[end]), "<end_of_turn>");
        assert_eq!(tokenizer.token_id("<end_of_turn>"), Some(end));
        assert_eq!(tokenizer.token_id("ab"), Some(ab));
    }

    #[test]
    fn unsupported_tokenizer_lists_supported_pairs_in_column() {
        let error = TokenizerError::UnsupportedTokenizer {
            model: String::from("gpt2"),
            pre: String::from("refact"),
        }
        .to_string();
        let lines: Vec<&str> = error.lines().collect();
        assert_eq!(lines[0], "tokenizer gpt2/refact is not supported");
        assert_eq!(lines[1], "supported tokenizers:");
        assert_eq!(lines.len(), SUPPORTED_TOKENIZERS.len() + 2);
        for (index, (model, pre)) in SUPPORTED_TOKENIZERS.iter().enumerate() {
            assert_eq!(lines[index + 2], alloc::format!("  {model}/{pre}"));
        }
    }

    #[test]
    fn rejects_special_token_id_outside_vocabulary() {
        let (tokens, types, scores) = spm_vocab();
        let bad = tokenizer_bytes_with_special(
            "llama",
            "default",
            &tokens,
            &types,
            &scores,
            Some(("tokenizer.ggml.eos_token_id", tokens.len() as u32)),
        );
        let gguf = Gguf::open(bad.as_slice()).expect("parse");
        assert!(matches!(
            Tokenizer::from_gguf(&gguf).err(),
            Some(TokenizerError::BadSpecialToken(
                "tokenizer.ggml.eos_token_id"
            ))
        ));
        let good = tokenizer_bytes_with_special(
            "llama",
            "default",
            &tokens,
            &types,
            &scores,
            Some(("tokenizer.ggml.eos_token_id", tokens.len() as u32 - 1)),
        );
        let gguf = Gguf::open(good.as_slice()).expect("parse");
        let tokenizer = Tokenizer::from_gguf(&gguf).expect("valid special token");
        assert_eq!(tokenizer.eos_token_id(), Some(tokens.len() as u32 - 1));
    }

    #[test]
    fn rejects_malformed_spm_metadata() {
        let (mut tokens, mut types, mut scores) = spm_vocab();
        let id = id_of(&tokens, "ab") as usize;
        scores[id] = f32::NAN;
        assert_eq!(
            tokenizer(&tokens, &types, &scores).err().map(|e| e.to_string()),
            Some(String::from("token 262 has an invalid score"))
        );
        scores[id] = -1.0;
        let mut short = scores.clone();
        short.pop();
        assert!(matches!(
            tokenizer(&tokens, &types, &short).err(),
            Some(TokenizerError::ScoresMismatch { .. })
        ));
        types[id] = 1;
        let mut missing = tokens.clone();
        let zero = id_of(&tokens, "<0x00>") as usize;
        missing.remove(zero);
        let mut missing_types = types.clone();
        missing_types.remove(zero);
        let mut missing_scores = scores.clone();
        missing_scores.remove(zero);
        assert_eq!(
            tokenizer(&missing, &missing_types, &missing_scores)
                .err()
                .map(|e| e.to_string()),
            Some(String::from("vocabulary has no symbol for byte 0"))
        );
        let bad = String::from("<0xZZ>");
        tokens[zero] = bad;
        assert!(matches!(
            tokenizer(&tokens, &types, &scores).err(),
            Some(TokenizerError::MissingByteToken(0))
        ));
        let unsupported =
            tokenizer_bytes("llama", "qwen2", &tokens, &types, &scores);
        let gguf = Gguf::open(unsupported.as_slice()).expect("parse");
        assert!(matches!(
            Tokenizer::check_gguf(&gguf),
            Err(TokenizerError::UnsupportedTokenizer { .. })
        ));
    }
}
