mod bpe;
mod bytes;
mod nfc;
mod nfc_tables;
mod pre;
mod stream;
mod tables;
mod unicode;

pub use stream::StreamDecoder;
pub use tables::UNICODE_VERSION;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::gguf::{Gguf, MetaValue};
use crate::source::TensorSource;

const TOKENS_KEY: &str = "tokenizer.ggml.tokens";
const TYPES_KEY: &str = "tokenizer.ggml.token_type";
const MERGES_KEY: &str = "tokenizer.ggml.merges";
const MODEL_KEY: &str = "tokenizer.ggml.model";
const PRE_KEY: &str = "tokenizer.ggml.pre";

const TOKEN_TYPE_CONTROL: i32 = 3;
const TOKEN_TYPE_USER_DEFINED: i32 = 4;

const MODEL_GPT2: &str = "gpt2";
const PRE_QWEN2: &str = "qwen2";
const SUPPORTED_TOKENIZERS: &[(&str, &str)] = &[(MODEL_GPT2, PRE_QWEN2)];

#[derive(Debug)]
pub enum TokenizerError {
    Gguf(crate::gguf::GgufError),
    MissingMetadata(&'static str),
    UnsupportedTokenizer { model: String, pre: String },
    LengthMismatch { tokens: usize, types: usize },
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
                write!(f, "tokenizer {model}/{pre} is not supported, only ")?;
                for (index, (supported_model, supported_pre)) in
                    SUPPORTED_TOKENIZERS.iter().enumerate()
                {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{supported_model}/{supported_pre}")?;
                }
                Ok(())
            }
            Self::LengthMismatch { tokens, types } => write!(
                f,
                "token table has {tokens} entries but the type table has {types}"
            ),
            Self::MissingByteToken(byte) => write!(f, "vocabulary has no symbol for byte {byte}"),
            Self::BadMerge(line) => write!(f, "malformed merge {line:?}"),
            Self::MissingMergeResult(piece) => {
                write!(f, "merge result {piece:?} is not in vocabulary")
            }
        }
    }
}

struct SpecialToken {
    text: String,
    id: u32,
}

pub struct Tokenizer {
    tokens: Vec<String>,
    special_flags: Vec<bool>,
    specials: Vec<SpecialToken>,
    merges: bpe::MergeTable,
    byte_ids: [u32; 256],
    byte_chars: [u32; 256],
}

impl Tokenizer {
    pub fn check_gguf<S: TensorSource>(gguf: &Gguf<S>) -> Result<(), TokenizerError> {
        let model = require_str(gguf, MODEL_KEY)?;
        let pre = require_str(gguf, PRE_KEY)?;
        if SUPPORTED_TOKENIZERS
            .iter()
            .any(|(supported_model, supported_pre)| {
                *supported_model == model && *supported_pre == pre
            })
        {
            Ok(())
        } else {
            Err(TokenizerError::UnsupportedTokenizer {
                model: String::from(model),
                pre: String::from(pre),
            })
        }
    }

    pub fn from_gguf<S: TensorSource>(gguf: &Gguf<S>) -> Result<Self, TokenizerError> {
        Self::check_gguf(gguf)?;

        let tokens = gguf.string_array(require(gguf, TOKENS_KEY)?)?;
        let types = gguf.int32_array(require(gguf, TYPES_KEY)?)?;
        let merge_lines = gguf.string_array(require(gguf, MERGES_KEY)?)?;

        if tokens.len() != types.len() {
            return Err(TokenizerError::LengthMismatch {
                tokens: tokens.len(),
                types: types.len(),
            });
        }

        let index: BTreeMap<&str, u32> = tokens
            .iter()
            .enumerate()
            .map(|(id, token)| (token.as_str(), id as u32))
            .collect();

        let byte_chars = bytes::byte_chars();
        let mut byte_ids = [0u32; 256];
        for byte in 0..256usize {
            let symbol = char::from_u32(byte_chars[byte])
                .ok_or(TokenizerError::MissingByteToken(byte as u8))?;
            let mut buffer = [0u8; 4];
            let text = symbol.encode_utf8(&mut buffer);
            byte_ids[byte] = *index
                .get(text)
                .ok_or(TokenizerError::MissingByteToken(byte as u8))?;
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

        let mut specials = Vec::new();
        let mut special_flags = alloc::vec![false; tokens.len()];
        for (id, token) in tokens.iter().enumerate() {
            let kind = types[id];
            if kind == TOKEN_TYPE_CONTROL || kind == TOKEN_TYPE_USER_DEFINED {
                special_flags[id] = true;
                specials.push(SpecialToken {
                    text: token.clone(),
                    id: id as u32,
                });
            }
        }
        specials.sort_by(|left, right| right.text.len().cmp(&left.text.len()));

        Ok(Self {
            tokens,
            special_flags,
            specials,
            merges: bpe::MergeTable::new(entries),
            byte_ids,
            byte_chars,
        })
    }

    pub fn token_count(&self) -> usize {
        self.tokens.len()
    }

    pub fn merge_count(&self) -> usize {
        self.merges.len()
    }

    pub fn special_count(&self) -> usize {
        self.specials.len()
    }

    pub fn token(&self, id: u32) -> Option<&str> {
        self.tokens.get(id as usize).map(String::as_str)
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
        let mut rest = text;
        loop {
            let mut best: Option<(usize, u32, usize)> = None;
            for special in &self.specials {
                if let Some(position) = rest.find(special.text.as_str()) {
                    let better = match best {
                        Some((best_position, _, _)) => position < best_position,
                        None => true,
                    };
                    if better {
                        best = Some((position, special.id, special.text.len()));
                    }
                }
            }
            match best {
                Some((position, id, length)) => {
                    self.encode_plain(&rest[..position], out);
                    out.push(id);
                    rest = &rest[position + length..];
                }
                None => {
                    self.encode_plain(rest, out);
                    return;
                }
            }
        }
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
        for symbol in piece.chars() {
            if let Some(byte) = self.byte_of(symbol) {
                out.push(byte);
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
        let normalized = nfc::normalize(text);
        let text = normalized.as_str();
        if text.is_empty() {
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        let mut symbols = Vec::new();
        let mut buffer = [0u8; 4];
        for (start, end) in pre::split(&chars) {
            symbols.clear();
            for &symbol in &chars[start..end] {
                for &byte in symbol.encode_utf8(&mut buffer).as_bytes() {
                    symbols.push(self.byte_ids[byte as usize]);
                }
            }
            bpe::merge(&symbols, &self.merges, out);
        }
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
