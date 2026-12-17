use alloc::string::{String, ToString};
use core::fmt;

use crate::gguf::Gguf;
use crate::source::TensorSource;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ConfigError {
    Architecture(String),
    Missing(&'static str),
    Shape(&'static str),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Architecture(name) => write!(f, "architecture {name} is not qwen2"),
            Self::Missing(key) => write!(f, "metadata {key} is missing"),
            Self::Shape(key) => write!(f, "{key} is inconsistent with the tensor shapes"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Config {
    pub layers: usize,
    pub hidden: usize,
    pub feed_forward: usize,
    pub heads: usize,
    pub heads_kv: usize,
    pub head_dim: usize,
    pub vocab: usize,
    pub rms_epsilon: f32,
    pub rope_theta: f32,
}

impl Config {
    pub fn from_gguf<S: TensorSource>(gguf: &Gguf<S>) -> Result<Self, ConfigError> {
        let architecture = gguf
            .find_str("general.architecture")
            .ok_or(ConfigError::Missing("general.architecture"))?;
        if architecture != "qwen2" {
            return Err(ConfigError::Architecture(architecture.to_string()));
        }

        let layers = integer(gguf, "qwen2.block_count")?;
        let hidden = integer(gguf, "qwen2.embedding_length")?;
        let feed_forward = integer(gguf, "qwen2.feed_forward_length")?;
        let heads = integer(gguf, "qwen2.attention.head_count")?;
        let heads_kv = integer(gguf, "qwen2.attention.head_count_kv")?;
        let rms_epsilon = real(gguf, "qwen2.attention.layer_norm_rms_epsilon")?;
        let rope_theta = real(gguf, "qwen2.rope.freq_base")?;

        if layers == 0 {
            return Err(ConfigError::Shape("qwen2.block_count"));
        }
        if feed_forward == 0 {
            return Err(ConfigError::Shape("qwen2.feed_forward_length"));
        }
        if heads == 0 || hidden % heads != 0 {
            return Err(ConfigError::Shape("qwen2.attention.head_count"));
        }
        if heads_kv == 0 || !heads.is_multiple_of(heads_kv) {
            return Err(ConfigError::Shape("qwen2.attention.head_count_kv"));
        }
        let head_dim = hidden / heads;
        if !head_dim.is_multiple_of(2) {
            return Err(ConfigError::Shape("qwen2.embedding_length"));
        }
        if !(rms_epsilon.is_finite() && rms_epsilon > 0.0) {
            return Err(ConfigError::Shape("qwen2.attention.layer_norm_rms_epsilon"));
        }
        if !(rope_theta.is_finite() && rope_theta > 1.0) {
            return Err(ConfigError::Shape("qwen2.rope.freq_base"));
        }

        let embedding = gguf
            .tensor("token_embd.weight")
            .ok_or(ConfigError::Missing("token_embd.weight"))?;
        let dims = embedding.dimensions();
        if dims.len() != 2 || dims[0] as usize != hidden {
            return Err(ConfigError::Shape("token_embd.weight"));
        }
        let vocab = dims[1] as usize;
        if vocab == 0 {
            return Err(ConfigError::Shape("token_embd.weight"));
        }

        Ok(Self {
            layers,
            hidden,
            feed_forward,
            heads,
            heads_kv,
            head_dim,
            vocab,
            rms_epsilon,
            rope_theta,
        })
    }

    pub fn kv_dim(&self) -> usize {
        self.heads_kv * self.head_dim
    }
}

fn integer<S: TensorSource>(gguf: &Gguf<S>, key: &'static str) -> Result<usize, ConfigError> {
    let value = gguf.find_u64(key).ok_or(ConfigError::Missing(key))?;
    usize::try_from(value).map_err(|_| ConfigError::Shape(key))
}

fn real<S: TensorSource>(gguf: &Gguf<S>, key: &'static str) -> Result<f32, ConfigError> {
    let value = gguf.find_f64(key).ok_or(ConfigError::Missing(key))?;
    Ok(value as f32)
}
